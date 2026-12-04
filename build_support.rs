#![allow(dead_code)]

use std::fs;
use std::path::Path;

use serde::Deserialize;
use serde_yaml::Value;

#[derive(Debug, Default, Deserialize)]
pub struct StyleManifest {
    #[serde(default)]
    pub fonts: Vec<FontEntry>,
    #[serde(default)]
    pub icons: Vec<ThemeEntry>,
    #[serde(default)]
    pub cursors: Vec<ThemeEntry>,
}

#[derive(Debug, Deserialize)]
pub struct FontEntry {
    pub label: String,
    pub value: String,
    pub package: String,
    pub preview: String,
    #[serde(default)]
    pub monospace: bool,
}

#[derive(Debug, Deserialize)]
pub struct ThemeEntry {
    pub label: String,
    pub value: String,
    pub package: String,
    pub previews: Vec<String>,
    #[serde(default)]
    pub variant: String,
}

pub fn load_style_manifest(path: &Path) -> StyleManifest {
    fs::read_to_string(path)
        .ok()
        .and_then(|text| serde_json::from_str(&text).ok())
        .unwrap_or_default()
}

pub fn scheme_warning(dir: Option<&str>, has_schemes: bool) -> Option<String> {
    match (dir, has_schemes) {
        (None, _) => Some("TINTED_SCHEMES_DIR unset; theme page will be a text field".to_string()),
        (Some(dir), false) => Some(format!("{dir} yielded no base16 schemes; check layout")),
        _ => None,
    }
}

pub fn sorted_deduped(mut schemes: Vec<(String, [String; 16])>) -> Vec<(String, [String; 16])> {
    schemes.sort_by(|a, b| a.0.cmp(&b.0));
    schemes.dedup_by(|a, b| a.0 == b.0);
    schemes
}

pub fn rerun_directives(style_dir: &Path) -> Vec<String> {
    let manifest = style_dir.join("manifest.json");
    vec![
        "cargo:rerun-if-env-changed=TINTED_SCHEMES_DIR".to_string(),
        format!("cargo:rerun-if-changed={}", style_dir.display()),
        format!("cargo:rerun-if-changed={}", manifest.display()),
    ]
}

/// Recursively collect every base16 scheme under `dir`.
pub fn collect(dir: &Path, out: &mut Vec<(String, [String; 16])>) {
    let Ok(entries) = fs::read_dir(dir) else {
        return;
    };
    for entry in entries.flatten() {
        let path = entry.path();
        if path.is_dir() {
            collect(&path, out);
        } else if let Some(ext) = path.extension().and_then(|e| e.to_str()) {
            if (ext == "yaml" || ext == "yml") && is_base16(&path) {
                if let Some(item) = parse_scheme(&path) {
                    out.push(item);
                }
            }
        }
    }
}

pub fn parse_scheme(path: &Path) -> Option<(String, [String; 16])> {
    let text = fs::read_to_string(path).ok()?;
    let stem = path.file_stem().and_then(|s| s.to_str())?;
    parse_scheme_text(&text, stem)
}

pub fn parse_scheme_text(text: &str, stem: &str) -> Option<(String, [String; 16])> {
    let value: Value = serde_yaml::from_str(text).ok()?;
    let palette = value.get("palette")?;
    let mut colors = std::array::from_fn(|_| String::new());
    for (i, slot) in colors.iter_mut().enumerate() {
        let upper = palette.get(format!("base{i:02X}"));
        let lower = palette.get(format!("base{i:02x}"));
        let raw = upper.or(lower)?.as_str()?;
        *slot = normalize_color(raw)?;
    }
    Some((slug(stem), colors))
}

pub fn is_base16(path: &Path) -> bool {
    let prefixed = path
        .file_stem()
        .and_then(|s| s.to_str())
        .is_some_and(|s| s.starts_with("base16-"));
    let parent = path
        .parent()
        .and_then(|p| p.file_name())
        .and_then(|s| s.to_str());
    prefixed || parent == Some("base16")
}

pub fn slug(stem: &str) -> String {
    stem.strip_prefix("base16-").unwrap_or(stem).to_string()
}

fn normalize_color(raw: &str) -> Option<String> {
    let t = raw.trim().trim_start_matches('#');
    if t.len() == 6 && t.chars().all(|c| c.is_ascii_hexdigit()) {
        Some(format!("#{}", t.to_lowercase()))
    } else {
        None
    }
}
