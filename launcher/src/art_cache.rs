// SPDX-License-Identifier: MIT
use std::{fs, io, path::Path};

/// ART embeds absolute inputs in its compilation cache. Reuse an immutable
/// installation-wide path for identical VM libraries and boot jars.
pub fn prepare(root: &Path, install: &Path) -> io::Result<()> {
    let key = fs::read_to_string(root.join("distribution/art-key"))?;
    let key = key.trim();
    if key.len() != 64 || !key.bytes().all(|c| c.is_ascii_hexdigit()) {
        return Err(io::Error::other("Invalid ART component digest"));
    }
    let pool = install.join("art-components");
    let target = pool.join(key);
    if target.is_dir() {
        return Ok(());
    }
    let manifest: serde_json::Value =
        serde_json::from_slice(&fs::read(root.join("release.json"))?)?;
    let files = manifest["files"]
        .as_object()
        .ok_or_else(|| io::Error::other("Missing file manifest"))?;
    fs::create_dir_all(&pool)?;
    let mut counter = 0;
    let temp = loop {
        let path = pool.join(format!(".stage-{}-{counter}", std::process::id()));
        match fs::create_dir(&path) {
            Ok(()) => break path,
            Err(e) if e.kind() == io::ErrorKind::AlreadyExists => counter += 1,
            Err(e) => return Err(e),
        }
    };
    let result = (|| {
        for (name, entry) in files {
            if !(name.starts_with("prefix/lib/art/")
                || name.starts_with("prefix/lib/java/")
                || name == "prefix/bin/dex2oat")
            {
                continue;
            }
            if entry["type"] != "file"
                || !Path::new(name)
                    .components()
                    .all(|c| matches!(c, std::path::Component::Normal(_)))
            {
                return Err(io::Error::other("Unexpected ART component"));
            }
            let source = root.join(name);
            let dest = temp.join(name);
            fs::create_dir_all(dest.parent().unwrap())?;
            if fs::hard_link(&source, &dest).is_err() {
                fs::copy(source, dest)?;
            }
        }
        match fs::rename(&temp, &target) {
            Err(_) if target.is_dir() => Ok(()), // Another profile installed it.
            result => result,
        }
    })();
    if temp.exists() {
        let _ = fs::remove_dir_all(temp);
    }
    result
}
