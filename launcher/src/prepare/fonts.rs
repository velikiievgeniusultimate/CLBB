// SPDX-License-Identifier: GPL-3.0-or-later
use super::{invalid, link_to, write_changed, CONFIGS};
use std::{
    collections::BTreeMap,
    fs, io,
    path::{Path, PathBuf},
    process::Command,
};

const FAMILIES: [(&str, &str, &str); 3] = [
    ("sans-serif", "NotoSans-Regular.ttf", "DejaVuSans.ttf"),
    ("serif", "NotoSerif-Regular.ttf", "DejaVuSerif.ttf"),
    (
        "monospace",
        "NotoSansMono-Regular.ttf",
        "DejaVuSansMono.ttf",
    ),
];
const HEADER: &str = "<?xml version='1.0' encoding='utf-8'?>\n";

fn xml_text(name: &str) -> String {
    name.replace('&', "&amp;")
        .replace('<', "&lt;")
        .replace('>', "&gt;")
}

pub(super) fn prepare(state: &Path) -> io::Result<()> {
    let fonts = state.join("system/fonts");
    let etc = state.join("system/etc");
    fs::create_dir_all(&fonts)?;
    fs::create_dir_all(&etc)?;
    let output = Command::new("fc-list")
        .args(["--format", "%{file}\t%{family[0]}\t%{style[0]}\t%{index}\n"])
        .output()?;
    if !output.status.success() {
        return Err(invalid("Fontconfig could not list installed fonts"));
    }
    let mut files = BTreeMap::new();
    for row in std::str::from_utf8(&output.stdout)
        .map_err(|e| invalid(e.to_string()))?
        .lines()
    {
        let mut fields = row.split('\t');
        let (Some(file), Some(_), Some(style), Some("0"), None) = (
            fields.next(),
            fields.next(),
            fields.next(),
            fields.next(),
            fields.next(),
        ) else {
            continue;
        };
        let path = PathBuf::from(file);
        let Some(name) = path.file_name().and_then(|n| n.to_str()) else {
            continue;
        };
        if !["Noto", "DejaVuSans", "DejaVuSerif"]
            .iter()
            .any(|prefix| name.starts_with(prefix))
        {
            continue;
        }
        if !(style.contains("Regular")
            || name == "NotoColorEmoji.ttf"
            || FAMILIES.iter().any(|f| f.2 == name))
        {
            continue;
        }
        if path.is_file() {
            files.entry(name.to_string()).or_insert(path);
        }
    }
    let mut selected = Vec::new();
    let mut modern = format!("{HEADER}<familyset version=\"22\">");
    for (family, preferred, fallback) in FAMILIES {
        let name = if files.contains_key(preferred) {
            preferred
        } else if files.contains_key(fallback) {
            fallback
        } else {
            return Err(invalid(format!(
                "Missing system font: {preferred} or {fallback}"
            )));
        };
        selected.push(name);
        modern.push_str(&format!("\n  <family name=\"{family}\">\n    <font weight=\"400\" style=\"normal\">{name}</font>\n  </family>"));
    }
    for (name, path) in &files {
        link_to(&fonts.join(name), path)?;
    }
    for alias in [
        "arial",
        "Arial",
        "Arial Unicode MS",
        "helvetica",
        "Roboto",
        "Droid Sans",
        "sans",
    ] {
        modern.push_str(&format!("\n  <alias name=\"{alias}\" to=\"sans-serif\" />"));
    }
    let others: Vec<_> = files
        .keys()
        .map(String::as_str)
        .filter(|name| !selected.contains(name))
        .collect();
    for name in others
        .iter()
        .filter(|n| **n != "NotoColorEmoji.ttf")
        .chain(others.iter().filter(|n| **n == "NotoColorEmoji.ttf"))
    {
        modern.push_str(&format!(
            "\n  <family>\n    <font weight=\"400\" style=\"normal\">{}</font>\n  </family>",
            xml_text(name)
        ));
    }
    modern.push_str("\n</familyset>");
    write_changed(&etc.join(CONFIGS[0]), modern.as_bytes(), 0o644)?;
    for &config in &CONFIGS[1..] {
        let mut legacy = format!("{HEADER}<familyset>");
        for (i, name) in selected.iter().chain(&others).enumerate() {
            legacy.push_str("\n  <family>");
            if config == "system_fonts.xml" && i < FAMILIES.len() {
                legacy.push_str(&format!(
                    "\n    <nameset>\n      <name>{}</name>\n    </nameset>",
                    FAMILIES[i].0
                ));
            }
            legacy.push_str(&format!(
                "\n    <fileset>\n      <file>{}</file>\n    </fileset>\n  </family>",
                xml_text(name)
            ));
        }
        legacy.push_str("\n</familyset>");
        write_changed(&etc.join(config), legacy.as_bytes(), 0o644)?;
    }
    for dir in [state.join("etc"), state.join("vendor/etc")] {
        fs::create_dir_all(&dir)?;
        for name in CONFIGS {
            let path = dir.join(name);
            if let Err(error) = fs::symlink_metadata(&path) {
                if error.kind() != io::ErrorKind::NotFound {
                    return Err(error);
                }
                link_to(&path, &etc.join(name))?;
            }
        }
    }
    fs::create_dir_all(state.join("cache"))?;
    let manifest = serde_json::json!({"count":files.len(),"primary":selected,"files":files});
    let mut bytes = serde_json::to_vec_pretty(&manifest)?;
    bytes.push(b'\n');
    write_changed(
        &state.join("cache/system-fonts-manifest.json"),
        &bytes,
        0o644,
    )?;
    eprintln!("CLBB_SYSTEM_FONTS_READY={}", files.len());
    Ok(())
}
