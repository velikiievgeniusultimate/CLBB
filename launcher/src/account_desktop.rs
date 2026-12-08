// SPDX-License-Identifier: MIT
use std::{
    env, fs,
    io::{self, Read, Write},
    os::unix::{ffi::OsStrExt, net::UnixStream, process::CommandExt},
    path::{Path, PathBuf},
    process::{Command, Stdio},
    time::Duration,
};

fn managed_socket(install: &Path) -> io::Result<PathBuf> {
    // Match the existing per-install coordinator, including installations with
    // non-UTF-8 paths. coreutils is already required by the release verifier.
    let mut sha = Command::new("sha256sum")
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .spawn()?;
    sha.stdin
        .take()
        .unwrap()
        .write_all(fs::canonicalize(install)?.as_os_str().as_bytes())?;
    let result = sha.wait_with_output()?;
    let digest = std::str::from_utf8(&result.stdout)
        .ok()
        .and_then(|s| s.get(..16))
        .filter(|hex| hex.bytes().all(|c| c.is_ascii_hexdigit()))
        .filter(|_| result.status.success())
        .ok_or_else(|| io::Error::other("Cannot identify CLBB installation"))?;
    unsafe extern "C" {
        fn getuid() -> u32;
    }
    let run = env::var_os("XDG_RUNTIME_DIR")
        .map(PathBuf::from)
        .unwrap_or_else(|| PathBuf::from(format!("/run/user/{}", unsafe { getuid() })));
    Ok(run.join("clbb").join(format!("accounts-{digest}.sock")))
}

fn request(mut socket: UnixStream) -> io::Result<()> {
    socket.set_read_timeout(Some(Duration::from_secs(30)))?;
    socket.set_write_timeout(Some(Duration::from_secs(2)))?;
    socket.write_all(b"desktop\n")?;
    let mut response = String::new();
    socket.take(4096).read_to_string(&mut response)?;
    if response.starts_with("OK\n") {
        return Ok(());
    }
    Err(io::Error::other(
        response
            .strip_prefix("ERR\n")
            .unwrap_or("Служба аккаунтов CLBB не ответила.")
            .trim()
            .to_owned(),
    ))
}

pub fn activate(script: &Path, install: Option<&Path>) -> io::Result<()> {
    let path = match install {
        Some(root) => managed_socket(root)?,
        None => {
            PathBuf::from(env::var_os("HOME").ok_or_else(|| io::Error::other("HOME is unset"))?)
                .join(".local/share/clbb-debug-instances/.accounts.sock")
        }
    };
    match UnixStream::connect(path) {
        Ok(stream) => request(stream),
        Err(e)
            if matches!(
                e.kind(),
                io::ErrorKind::NotFound | io::ErrorKind::ConnectionRefused
            ) =>
        {
            Err(Command::new("python3")
                .arg("-B")
                .arg(script)
                .arg("desktop")
                .exec())
        }
        Err(e) => Err(e),
    }
}
