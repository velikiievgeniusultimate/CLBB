// SPDX-License-Identifier: GPL-3.0-or-later
use super::{invalid, link_to};
use std::collections::BTreeMap;
use std::fs::{self, File};
use std::io::{self, Read};
use std::path::Path;
use std::process::{Command, Stdio};

pub(super) fn prepare(root: &Path, state: &Path) -> io::Result<()> {
    let apks = crate::apk_set::paths(state)?;
    if !apks.is_empty() {
        if let Some(count) = crate::apk_set::cached(state, &crate::apk_set::identity(&apks)?) {
            eprintln!("CLBB_NATIVE_LIBRARIES=current count={count}");
        } else {
            let binary = root.join("bin/clbb-native-libraries");
            let binary = if binary.is_file() {
                binary
            } else {
                std::env::current_exe()?.with_file_name("clbb-native-libraries")
            };
            let status = Command::new(binary)
                .arg(state)
                .stdout(Stdio::from(io::stderr()))
                .status()?;
            if !status.success() {
                return Err(invalid("Could not prepare ARM64 native libraries"));
            }
        }
    }
    let source = state.join("data/base.apk_/files/dragon2017/assets/comlibs/arm64-v8a");
    let aliases = state.join("data/native-plugin-aliases");
    fs::create_dir_all(&aliases)?;
    let mut expected = BTreeMap::new();
    match fs::read_dir(&source) {
        Ok(entries) => {
            for entry in entries {
                let entry = entry?;
                let path = entry.path();
                let Some(name) = path.file_stem().and_then(|s| s.to_str()) else {
                    continue;
                };
                if !name.starts_with("lib") || !path.extension().is_some_and(|s| s == "bytes") {
                    continue;
                }
                let mut header = [0; 20];
                match File::open(&path)?.read_exact(&mut header) {
                    Ok(()) if header[..6] == *b"\x7fELF\x02\x01" && header[18..] == [183, 0] => {
                        expected.insert(format!("{name}.so"), path.canonicalize()?);
                    }
                    Ok(()) => {}
                    Err(error) if error.kind() == io::ErrorKind::UnexpectedEof => {}
                    Err(error) => return Err(error),
                }
            }
        }
        Err(error) if error.kind() == io::ErrorKind::NotFound => {}
        Err(error) => return Err(error),
    }
    for entry in fs::read_dir(&aliases)? {
        let entry = entry?;
        if entry.file_type()?.is_symlink()
            && entry.file_name().to_str().is_some_and(|name| {
                name.starts_with("lib") && name.ends_with(".so") && !expected.contains_key(name)
            })
        {
            fs::remove_file(entry.path())?;
        }
    }
    for (name, payload) in expected {
        link_to(&aliases.join(name), &payload)?;
    }
    Ok(())
}
