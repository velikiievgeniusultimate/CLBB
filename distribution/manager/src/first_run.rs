// SPDX-License-Identifier: GPL-3.0-or-later
use super::{fetch, import_game, verify, Result};
use serde_json::{json, Value};
use std::{
    env, fs,
    io::{Read, Write},
    os::unix::{fs::DirBuilderExt, process::CommandExt},
    path::{Path, PathBuf},
    process::{Child, Command, Stdio},
    thread,
    time::{Duration, Instant},
};

const LOCAL: &str = "Выбрать локальный APK";
const HELP: &str = "Где взять APK";
const GUIDE: &str = include_str!("../../apk-help.txt");
const STALL: Duration = Duration::from_secs(20);

fn state(root: &Path) -> PathBuf {
    env::var_os("CLBB_STATE_ROOT")
        .map(PathBuf::from)
        .unwrap_or_else(|| root.join("state"))
}

struct Source {
    url: String,
    hash: String,
    bytes: u64,
    partial: PathBuf,
}

impl Source {
    fn open(root: &Path) -> Result<Self> {
        let v: Value = serde_json::from_str(include_str!("../../game-apk.json"))?;
        let url = v["download_url"]
            .as_str()
            .filter(|u| u.starts_with("https://"))
            .ok_or("Invalid HTTPS APK URL")?;
        let hash = v["sha256"]
            .as_str()
            .filter(|h| h.len() == 64 && h.bytes().all(|c| c.is_ascii_hexdigit()))
            .ok_or("Invalid APK SHA256")?;
        let bytes = v["size_bytes"]
            .as_u64()
            .filter(|v| *v > 0)
            .ok_or("Missing APK size")?;
        let cache = state(root).join("cache/apk-download");
        fs::DirBuilder::new()
            .recursive(true)
            .mode(0o700)
            .create(&cache)?;
        Ok(Self {
            url: url.into(),
            hash: hash.into(),
            bytes,
            partial: cache.join(format!("{hash}.part.apk")),
        })
    }
}

// This worker owns only the resumable download and its checksum. Import and
// activation happen in the parent after the cancellable worker has finished.
pub fn download(root: &Path) -> Result<Value> {
    let source = Source::open(root)?;
    let len = fs::metadata(&source.partial)
        .map(|m| m.len())
        .unwrap_or_default();
    if len > source.bytes {
        fs::remove_file(&source.partial)?;
    }
    if len != source.bytes {
        fetch(&source.url, Some(&source.partial))?;
    }
    if let Err(e) = verify(&source.partial, &source.hash) {
        fs::remove_file(&source.partial)?;
        return Err(e);
    }
    Ok(json!({"state":"verified"}))
}

struct Transfer(Child);
impl Drop for Transfer {
    fn drop(&mut self) {
        if matches!(self.0.try_wait(), Ok(None)) {
            unsafe extern "C" {
                fn kill(pid: i32, signal: i32) -> i32;
            }
            // Only our dedicated worker group; curl and sha256sum inherit it.
            unsafe {
                kill(-(self.0.id() as i32), 15);
            }
            let _ = self.0.wait();
        }
    }
}

fn zenity() -> Command {
    let mut z = Command::new("zenity");
    z.args(["--title=CLBB — Установка Mobile Legends", "--width=560"]);
    z
}

struct Window(Child);
impl Drop for Window {
    fn drop(&mut self) {
        let _ = self.0.kill();
        let _ = self.0.wait();
    }
}

fn progress() -> Result<Window> {
    Ok(Window(
        zenity()
            .args([
                "--progress",
                "--percentage=0",
                "--auto-close",
                "--cancel-label=Отмена",
                "--text=Подключение к серверу…",
            ])
            .arg(format!("--extra-button={LOCAL}"))
            .arg(format!("--extra-button={HELP}"))
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .spawn()?,
    ))
}

fn show_help() -> Result<()> {
    // All guide text is bundled with CLBB. GTK links open in the user's browser.
    let markup = GUIDE
        .lines()
        .map(|line| {
            let escaped = line
                .replace('&', "&amp;")
                .replace('<', "&lt;")
                .replace('>', "&gt;");
            if line.starts_with("https://") {
                format!("<a href=\"{escaped}\">{escaped}</a>")
            } else {
                escaped
            }
        })
        .collect::<Vec<_>>()
        .join("\n");
    zenity()
        .args([
            "--info",
            "--title=CLBB — Где взять APK",
            "--ok-label=Понятно",
        ])
        .arg(format!("--text={markup}"))
        .status()?;
    Ok(())
}

enum Choice {
    Downloaded,
    Local,
    Cancel,
    Retry,
}

fn transfer_label(received: u64, total: u64, idle: Duration) -> String {
    if received >= total {
        return "Проверка SHA-256…".to_string();
    }
    let mut label = format!(
        "Загрузка Mobile Legends · {:.1} из {:.1} МБ",
        received as f64 / 1e6,
        total as f64 / 1e6
    );
    if idle >= STALL {
        label.push_str("   Данные не поступают. Вы можете выбрать локальный APK.");
    }
    label
}

fn transfer(root: &Path, source: &Source) -> Result<Choice> {
    let mut window = progress()?;
    let mut worker = Transfer(
        Command::new(env::current_exe()?)
            .arg("--download-first-apk")
            .env("CLBB_STATE_ROOT", state(root))
            .process_group(0)
            .stdout(Stdio::null())
            .spawn()?,
    );
    let mut last_size = None;
    let mut last_change = Instant::now();
    let mut previous = String::new();
    loop {
        if window.0.try_wait()?.is_some() {
            let mut answer = String::new();
            if let Some(mut out) = window.0.stdout.take() {
                out.read_to_string(&mut answer)?;
            }
            match answer.trim() {
                LOCAL => return Ok(Choice::Local),
                HELP => {
                    show_help()?;
                    window = progress()?;
                    previous.clear();
                }
                _ => return Ok(Choice::Cancel),
            }
        }
        if let Some(status) = worker.0.try_wait()? {
            if status.success() {
                return Ok(Choice::Downloaded);
            }
            drop(window);
            return recovery(
                "Загрузка APK прервалась. Можно продолжить загрузку или установить свой файл.",
            );
        }
        let bytes = fs::metadata(&source.partial)
            .map(|m| m.len())
            .unwrap_or_default();
        if last_size != Some(bytes) {
            last_change = Instant::now();
            last_size = Some(bytes);
        }
        let pct = (bytes as f64 / source.bytes as f64 * 100.).min(99.) as u32;
        let message = transfer_label(bytes, source.bytes, last_change.elapsed());
        if message != previous {
            if let Some(input) = window.0.stdin.as_mut() {
                // A close and a progress update can cross. Read the user's
                // actual button choice at the top of the next iteration.
                let _ = writeln!(input, "{pct}\n# {}", message.replace('\n', "  "));
            }
            previous = message;
        }
        thread::sleep(Duration::from_millis(150));
    }
}

fn recovery(text: &str) -> Result<Choice> {
    loop {
        let out = zenity()
            .args([
                "--question",
                "--no-markup",
                "--ok-label=Продолжить загрузку",
                "--cancel-label=Отмена",
            ])
            .arg(format!("--extra-button={LOCAL}"))
            .arg(format!("--extra-button={HELP}"))
            .arg(format!("--text={text}"))
            .output()?;
        match String::from_utf8_lossy(&out.stdout).trim() {
            LOCAL => return Ok(Choice::Local),
            HELP => {
                show_help()?;
            }
            _ if out.status.success() => return Ok(Choice::Retry),
            _ => return Ok(Choice::Cancel),
        }
    }
}

pub fn setup(root: &Path) -> Result<Value> {
    let source = Source::open(root)?;
    let lock = fs::OpenOptions::new()
        .read(true)
        .write(true)
        .create(true)
        .truncate(false)
        .open(source.partial.with_extension("lock"))?;
    match lock.try_lock() {
        Ok(()) => {}
        Err(fs::TryLockError::WouldBlock) => return Ok(json!({"state":"already_open"})),
        Err(fs::TryLockError::Error(error)) => return Err(error.into()),
    }
    if state(root).join("game/base.apk").is_file() {
        return Ok(json!({"state":"installed"}));
    }
    let mut action = Choice::Retry;
    loop {
        let paths = match action {
            Choice::Retry => {
                action = transfer(root, &source)?;
                continue;
            }
            Choice::Cancel => return Ok(json!({"state":"cancelled"})),
            Choice::Downloaded => vec![source.partial.to_string_lossy().into_owned()],
            Choice::Local => match super::pick_apks()? {
                Some(files) => files,
                None => {
                    action = Choice::Retry;
                    continue;
                }
            },
        };
        // The atomic importer owns the final commit. Finish it before launching.
        let win = Window(
            zenity()
                .args([
                    "--progress",
                    "--pulsate",
                    "--no-cancel",
                    "--text=Проверка пакета и установка игры…",
                ])
                .stdin(Stdio::piped())
                .spawn()?,
        );
        let result = import_game(root, &paths, false);
        drop(win);
        match result {
            Ok(info) => {
                let _ = fs::remove_file(&source.partial);
                return Ok(info);
            }
            Err(error) => {
                action = recovery(&format!("Не удалось установить APK. {error}"))?;
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn local_hint_only_appears_for_a_stalled_incomplete_download() {
        assert!(!transfer_label(1, 10, STALL - Duration::from_secs(1)).contains("локальный"));
        assert!(transfer_label(1, 10, STALL).contains("локальный"));
        assert!(transfer_label(0, 10, STALL).contains("локальный"));
        assert_eq!(transfer_label(10, 10, STALL), "Проверка SHA-256…");
    }
}
