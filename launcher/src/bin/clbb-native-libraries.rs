// SPDX-License-Identifier: GPL-3.0-or-later
//! Cold installation/repair path. libarchive decodes APK members into private
//! staging files. Only complete, validated ARM64 libraries reach the profile.
use serde_json::json;
use std::collections::BTreeMap;
use std::ffi::{c_char, c_int, c_void, CStr, CString};
use std::fs::{self, File, OpenOptions};
use std::io::{self, BufReader, Read, Write};
use std::os::unix::ffi::OsStrExt;
use std::os::unix::fs::{DirBuilderExt, PermissionsExt};
use std::path::{Path, PathBuf};
use std::ptr::NonNull;

#[path = "../apk_set.rs"]
mod apk_set;

#[link(name = "archive")]
unsafe extern "C" {
    fn archive_read_new() -> *mut c_void;
    fn archive_read_support_format_zip_seekable(a: *mut c_void) -> c_int;
    fn archive_read_open_filename(a: *mut c_void, p: *const c_char, block: usize) -> c_int;
    fn archive_read_next_header(a: *mut c_void, e: *mut *mut c_void) -> c_int;
    fn archive_entry_pathname(e: *mut c_void) -> *const c_char;
    fn archive_entry_size(e: *mut c_void) -> i64;
    fn archive_entry_filetype(e: *mut c_void) -> u32;
    fn archive_read_data(a: *mut c_void, p: *mut c_void, n: usize) -> isize;
    fn archive_error_string(a: *mut c_void) -> *const c_char;
    fn archive_read_free(a: *mut c_void) -> c_int;
}

struct Zip(NonNull<c_void>);
impl Drop for Zip {
    fn drop(&mut self) {
        unsafe {
            archive_read_free(self.0.as_ptr());
        }
    }
}

impl Zip {
    fn error(&self) -> io::Error {
        let msg = unsafe { archive_error_string(self.0.as_ptr()) };
        if msg.is_null() {
            return io::Error::other("APK reader failed");
        }
        io::Error::other(
            unsafe { CStr::from_ptr(msg) }
                .to_string_lossy()
                .into_owned(),
        )
    }
    fn open(path: &Path) -> io::Result<Self> {
        let path = CString::new(path.as_os_str().as_bytes())?;
        let zip = Self(
            NonNull::new(unsafe { archive_read_new() })
                .ok_or_else(|| io::Error::other("APK reader allocation failed"))?,
        );
        let a = zip.0.as_ptr();
        if unsafe { archive_read_support_format_zip_seekable(a) } != 0
            || unsafe { archive_read_open_filename(a, path.as_ptr(), 65536) } != 0
        {
            return Err(zip.error());
        }
        Ok(zip)
    }
    fn next_library(&mut self) -> io::Result<Option<(String, u64)>> {
        loop {
            let mut entry = std::ptr::null_mut();
            match unsafe { archive_read_next_header(self.0.as_ptr(), &mut entry) } {
                1 => return Ok(None), // ARCHIVE_EOF
                0 if !entry.is_null() => {}
                _ => return Err(self.error()),
            }
            let ptr = unsafe { archive_entry_pathname(entry) };
            if ptr.is_null() {
                return Err(io::Error::other("Unnamed APK entry"));
            }
            let raw = unsafe { CStr::from_ptr(ptr) }.to_bytes();
            let Some(name) = raw.strip_prefix(b"lib/arm64-v8a/") else {
                continue;
            };
            if unsafe { archive_entry_filetype(entry) } == 0o040000 {
                continue;
            }
            let name = std::str::from_utf8(name).map_err(io::Error::other)?;
            if name.contains(['/', '\\'])
                || !name.ends_with(".so")
                || unsafe { archive_entry_filetype(entry) } != 0o100000
            {
                return Err(io::Error::other("Invalid ARM64 native library entry"));
            }
            let size =
                u64::try_from(unsafe { archive_entry_size(entry) }).map_err(io::Error::other)?;
            return Ok(Some((name.to_owned(), size)));
        }
    }
}

impl Read for Zip {
    fn read(&mut self, buf: &mut [u8]) -> io::Result<usize> {
        let size =
            unsafe { archive_read_data(self.0.as_ptr(), buf.as_mut_ptr().cast(), buf.len()) };
        usize::try_from(size).map_err(|_| self.error())
    }
}

struct Staging(PathBuf);
impl Drop for Staging {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}
fn staging(parent: &Path) -> io::Result<Staging> {
    for index in 0..1000 {
        let path = parent.join(format!(".native-{}-{index}", std::process::id()));
        match fs::DirBuilder::new().mode(0o700).create(&path) {
            Ok(()) => return Ok(Staging(path)),
            Err(e) if e.kind() == io::ErrorKind::AlreadyExists => {}
            Err(e) => return Err(e),
        }
    }
    Err(io::Error::other(
        "Cannot create native library staging directory",
    ))
}

fn extract(state: &Path, apks: &[PathBuf], ids: &serde_json::Value) -> io::Result<usize> {
    const LIMIT: u64 = 2 << 30;
    let data = state.join("data/base.apk_");
    fs::create_dir_all(&data)?;
    let temp = staging(&data)?;
    let mut sizes = BTreeMap::new();
    let mut total = 0u64;
    for apk in apks {
        let mut zip = Zip::open(apk)?;
        while let Some((name, size)) = zip.next_library()? {
            if size > LIMIT - total {
                return Err(io::Error::other("Native APK payload exceeds 2 GiB"));
            }
            total += size;
            let path = temp.0.join(&name);
            if let Some(previous) = sizes.get(&name) {
                if *previous != size {
                    return Err(io::Error::other(
                        "Conflicting native libraries in split APKs",
                    ));
                }
                let mut existing = BufReader::new(File::open(&path)?);
                let mut left = [0; 65536];
                let mut right = [0; 65536];
                let mut remaining = size;
                while remaining > 0 {
                    let n = remaining.min(left.len() as u64) as usize;
                    zip.read_exact(&mut left[..n])?;
                    existing.read_exact(&mut right[..n])?;
                    if left[..n] != right[..n] {
                        return Err(io::Error::other(
                            "Conflicting native libraries in split APKs",
                        ));
                    }
                    remaining -= n as u64;
                }
                if zip.read(&mut left[..1])? != 0 {
                    return Err(io::Error::other("Invalid size in APK"));
                }
            } else {
                let mut file = File::create_new(&path)?;
                let written = io::copy(&mut (&mut zip).take(size + 1), &mut file)?;
                if written != size {
                    return Err(io::Error::other("Invalid native library size in APK"));
                }
                file.set_permissions(fs::Permissions::from_mode(0o644))?;
                sizes.insert(name, size);
            }
        }
    }
    let mut header = [0; 20];
    if !sizes.contains_key("libmain.so") {
        return Err(io::Error::other("APK set lacks ARM64 libmain.so"));
    }
    File::open(temp.0.join("libmain.so"))?.read_exact(&mut header)?;
    if header[..6] != *b"\x7fELF\x02\x01" || header[18..] != [183, 0] {
        return Err(io::Error::other("libmain.so is not ARM64"));
    }
    if apk_set::identity(apks)? != *ids {
        return Err(io::Error::other("APK set changed during preparation"));
    }
    let dest = data.join("lib");
    fs::create_dir_all(&dest)?;
    let cache_dir = state.join("cache");
    fs::create_dir_all(&cache_dir)?;
    let cache = cache_dir.join("native-apk-libraries.json");
    // A restart after a partially committed repair must revalidate every file.
    match fs::remove_file(&cache) {
        Ok(()) => {}
        Err(e) if e.kind() == io::ErrorKind::NotFound => {}
        Err(e) => return Err(e),
    }
    for (n, name) in sizes.keys().enumerate() {
        fs::rename(temp.0.join(name), dest.join(name))?;
        eprintln!("[CLBB native {}/{}] {}", n + 1, sizes.len(), name);
    }
    let cache_stage = staging(&cache_dir)?;
    let manifest = cache_stage.0.join("manifest");
    let mut file = File::create_new(&manifest)?;
    file.write_all(&serde_json::to_vec(
        &json!({"abi":"arm64-v8a","apks":ids,"libraries":sizes}),
    )?)?;
    fs::rename(manifest, cache)?;
    Ok(sizes.len())
}

fn run() -> io::Result<()> {
    let state = std::env::args_os()
        .nth(1)
        .map(PathBuf::from)
        .ok_or_else(|| io::Error::other("Expected profile directory"))?;
    let logs = state.join("logs");
    fs::create_dir_all(&logs)?;
    let lock = OpenOptions::new()
        .read(true)
        .write(true)
        .create(true)
        .truncate(false)
        .open(logs.join("clbb-launch.lock"))?;
    if std::env::var("CLBB_NATIVE_LOCK_HELD").as_deref() != Ok("1") {
        lock.try_lock()
            .map_err(|_| io::Error::other("Close CLBB before preparing libraries"))?;
    }
    let apks = apk_set::paths(&state)?;
    if apks.is_empty() {
        println!("{{\"state\":\"no_game\",\"libraries\":0}}");
        return Ok(());
    }
    let ids = apk_set::identity(&apks)?;
    let (result, count) = if let Some(count) = apk_set::cached(&state, &ids) {
        ("current", count)
    } else {
        ("prepared", extract(&state, &apks, &ids)?)
    };
    println!(
        "{}",
        json!({"state":result,"libraries":count,"abi":"arm64-v8a"})
    );
    Ok(())
}
fn main() {
    if let Err(e) = run() {
        eprintln!("CLBB: {e}");
        std::process::exit(1);
    }
}
