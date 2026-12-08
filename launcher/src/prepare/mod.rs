// SPDX-License-Identifier: GPL-3.0-or-later
//! Prepare one Linux profile under the launcher's per-profile lock.
mod fonts;
mod native;
use std::fs::{self, File, OpenOptions};
use std::io::{self, Read, Write};
use std::os::unix::fs::{symlink, DirBuilderExt, OpenOptionsExt, PermissionsExt};
use std::path::Path;
use std::sync::atomic::{AtomicU64, Ordering};

const CONFIGS: [&str; 3] = ["fonts.xml", "system_fonts.xml", "fallback_fonts.xml"];
static TEMP: AtomicU64 = AtomicU64::new(0);

fn invalid(message: impl Into<String>) -> io::Error {
    io::Error::new(io::ErrorKind::InvalidData, message.into())
}

fn write_changed(path: &Path, bytes: &[u8], mode: u32) -> io::Result<()> {
    match fs::read(path) {
        Ok(previous) if previous == bytes => return Ok(()),
        Err(error) if error.kind() != io::ErrorKind::NotFound => return Err(error),
        _ => {}
    }
    let (temp, mut file) = loop {
        let temp = path.with_file_name(format!(
            ".clbb-{}-{}",
            std::process::id(),
            TEMP.fetch_add(1, Ordering::Relaxed)
        ));
        match OpenOptions::new()
            .write(true)
            .create_new(true)
            .mode(mode)
            .open(&temp)
        {
            Ok(file) => break (temp, file),
            Err(error) if error.kind() == io::ErrorKind::AlreadyExists => continue,
            Err(error) => return Err(error),
        }
    };
    let result = (|| {
        file.write_all(bytes)?;
        file.set_permissions(fs::Permissions::from_mode(mode))?;
        if mode == 0o600 {
            file.sync_all()?;
        }
        fs::rename(&temp, path)
    })();
    if result.is_err() {
        let _ = fs::remove_file(temp);
    }
    result
}

fn link_to(target: &Path, destination: &Path) -> io::Result<()> {
    match fs::read_link(target) {
        Ok(current)
            if current == destination
                || (target
                    .canonicalize()
                    .ok()
                    .zip(destination.canonicalize().ok())
                    .is_some_and(|(a, b)| a == b)) =>
        {
            return Ok(())
        }
        Ok(_) => fs::remove_file(target)?,
        Err(error) if error.kind() == io::ErrorKind::NotFound => {}
        Err(error) => {
            return Err(io::Error::new(
                error.kind(),
                format!("{}: {error}", target.display()),
            ))
        }
    }
    symlink(destination, target)
}

fn identity(state: &Path) -> io::Result<String> {
    let dir = state.join("device");
    fs::DirBuilder::new()
        .recursive(true)
        .mode(0o700)
        .create(&dir)?;
    let lock = OpenOptions::new()
        .read(true)
        .write(true)
        .create(true)
        .truncate(false)
        .mode(0o600)
        .open(dir.join(".lock"))?;
    lock.lock()?;
    let path = dir.join("android-id");
    match fs::read_to_string(&path) {
        Ok(text) => {
            let value = text.trim();
            if value.len() != 16
                || !value
                    .bytes()
                    .all(|c| c.is_ascii_digit() || (b'a'..=b'f').contains(&c))
            {
                return Err(invalid("Invalid local Android identity"));
            }
            Ok(value.to_string())
        }
        Err(error) if error.kind() == io::ErrorKind::NotFound => {
            let mut random = [0; 8];
            File::open("/dev/urandom")?.read_exact(&mut random)?;
            let value = format!("{:016x}", u64::from_be_bytes(random));
            write_changed(&path, format!("{value}\n").as_bytes(), 0o600)?;
            Ok(value)
        }
        Err(error) => Err(error),
    }
}

fn guest_root(state: &Path, root: &Path) -> io::Result<()> {
    let target = state.join("guest-root");
    fs::create_dir_all(&target)?;
    let directories = ["system", "etc", "vendor"];
    for entry in fs::read_dir(root.join("prefix/share/libnb-qemu-guest"))? {
        let entry = entry?;
        if !directories.iter().any(|name| entry.file_name() == *name) {
            link_to(
                &target.join(entry.file_name()),
                &entry.path().canonicalize()?,
            )?;
        }
    }
    for name in directories {
        link_to(&target.join(name), &state.join(name))?;
    }
    for name in CONFIGS {
        if !target.join("system/etc").join(name).is_file() {
            return Err(invalid(format!("Missing guest font configuration: {name}")));
        }
    }
    Ok(())
}

pub fn run(root: &Path, state: &Path) -> io::Result<String> {
    fs::create_dir_all(state)?;
    let state = state.canonicalize()?;
    let value = identity(&state)?;
    native::prepare(root, &state)?;
    fonts::prepare(&state)?;
    guest_root(&state, root)?;
    Ok(value)
}
