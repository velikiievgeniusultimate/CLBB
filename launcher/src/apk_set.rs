// SPDX-License-Identifier: GPL-3.0-or-later
use serde_json::{json, Value};
use std::{
    fs, io,
    os::unix::fs::MetadataExt,
    path::{Path, PathBuf},
};

pub fn paths(state: &Path) -> io::Result<Vec<PathBuf>> {
    let game = state.join("game");
    if !game.join("base.apk").is_file() {
        return Ok(Vec::new());
    }
    let mut splits = Vec::new();
    for entry in fs::read_dir(&game)? {
        let entry = entry?;
        let name = entry.file_name();
        if name
            .to_str()
            .is_some_and(|s| s.starts_with("split_") && s.ends_with(".apk"))
        {
            splits.push(entry.path());
        }
    }
    splits.sort_unstable();
    let apks: Vec<PathBuf> = std::iter::once(game.join("base.apk"))
        .chain(splits)
        .collect();
    Ok(apks)
}

pub fn identity(apks: &[PathBuf]) -> io::Result<Value> {
    let mut ids = Vec::new();
    for file in apks {
        let stat = fs::metadata(file)?;
        let mtime = i128::from(stat.mtime()) * 1_000_000_000 + i128::from(stat.mtime_nsec());
        let Ok(mtime) = i64::try_from(mtime) else {
            return Err(io::Error::other("Unsupported APK modification time"));
        };
        ids.push(json!({"name":file.file_name().and_then(|n| n.to_str()),"size":stat.len(),"mtime_ns":mtime}));
    }
    Ok(Value::Array(ids))
}

pub fn cached(state: &Path, ids: &Value) -> Option<usize> {
    let path = state.join("cache/native-apk-libraries.json");
    let Some(cache) = fs::read(&path)
        .ok()
        .and_then(|b| serde_json::from_slice::<Value>(&b).ok())
    else {
        return None;
    };
    if cache["abi"] != "arm64-v8a" || cache["apks"] != *ids {
        return None;
    }
    let Some(libs) = cache["libraries"].as_object() else {
        return None;
    };
    if !libs.contains_key("libmain.so") {
        return None;
    }
    let directory = state.join("data/base.apk_/lib");
    for (name, size) in libs {
        if Path::new(name).file_name().and_then(|v| v.to_str()) != Some(name)
            || !name.ends_with(".so")
        {
            return None;
        }
        let Ok(stat) = fs::metadata(directory.join(name)) else {
            return None;
        };
        if !stat.is_file() || Some(stat.len()) != size.as_u64() {
            return None;
        }
    }
    Some(libs.len())
}
