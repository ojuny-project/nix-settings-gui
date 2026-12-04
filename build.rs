use std::env;
use std::fs;
use std::path::{Path, PathBuf};

#[path = "build_support.rs"]
mod build_support;

fn main() {
    let schemes_dir = env::var("TINTED_SCHEMES_DIR").ok();
    let mut schemes: Vec<(String, [String; 16])> = Vec::new();
    if let Some(dir) = &schemes_dir {
        build_support::collect(Path::new(dir), &mut schemes);
    }
    let schemes = build_support::sorted_deduped(schemes);
    if let Some(warning) =
        build_support::scheme_warning(schemes_dir.as_deref(), !schemes.is_empty())
    {
        println!("cargo:warning={warning}");
    }

    let mut out = String::from("pub static SCHEMES: &[(&str, [&str; 16])] = &[\n");
    for (name, palette) in &schemes {
        let colors: Vec<String> = palette.iter().map(|c| format!("\"{c}\"")).collect();
        out.push_str(&format!("    (\"{}\", [{}]),\n", name, colors.join(", ")));
    }
    out.push_str("];\n");

    let dest = PathBuf::from(env::var("OUT_DIR").unwrap()).join("schemes.rs");
    fs::write(dest, out).expect("write schemes.rs");

    style_catalog_code();
}

fn rust_string(value: &str) -> String {
    format!("{value:?}")
}

fn embedded(path: &str) -> String {
    format!(
        "include_bytes!(concat!(env!(\"CARGO_MANIFEST_DIR\"), \"/assets/style-catalog/{path}\"))"
    )
}

fn style_catalog_code() {
    let dir = Path::new(env!("CARGO_MANIFEST_DIR")).join("assets/style-catalog");
    for directive in build_support::rerun_directives(&dir) {
        println!("{directive}");
    }
    let manifest_path = dir.join("manifest.json");
    let manifest = build_support::load_style_manifest(&manifest_path);

    let mut out = String::new();
    out.push_str("pub static FONTS: &[super::StyleEntry] = &[\n");
    for entry in &manifest.fonts {
        out.push_str(&format!(
            "    super::StyleEntry {{ label: {}, value: {}, package: {}, preview: Some({}), previews: &[], monospace: {}, variant: \"\" }},\n",
            rust_string(&entry.label),
            rust_string(&entry.value),
            rust_string(&entry.package),
            embedded(&entry.preview),
            entry.monospace,
        ));
    }
    out.push_str("];\n");

    out.push_str("pub static ICON_THEMES: &[super::StyleEntry] = &[\n");
    for entry in &manifest.icons {
        let previews: Vec<String> = entry.previews.iter().map(|path| embedded(path)).collect();
        out.push_str(&format!(
            "    super::StyleEntry {{ label: {}, value: {}, package: {}, preview: None, previews: &[{}], monospace: false, variant: {} }},\n",
            rust_string(&entry.label),
            rust_string(&entry.value),
            rust_string(&entry.package),
            previews.join(", "),
            rust_string(&entry.variant),
        ));
    }
    out.push_str("];\n");

    out.push_str("pub static CURSOR_THEMES: &[super::StyleEntry] = &[\n");
    for entry in &manifest.cursors {
        let previews: Vec<String> = entry.previews.iter().map(|path| embedded(path)).collect();
        out.push_str(&format!(
            "    super::StyleEntry {{ label: {}, value: {}, package: {}, preview: None, previews: &[{}], monospace: false, variant: \"\" }},\n",
            rust_string(&entry.label),
            rust_string(&entry.value),
            rust_string(&entry.package),
            previews.join(", "),
        ));
    }
    out.push_str("];\n");

    let dest = PathBuf::from(env::var("OUT_DIR").unwrap()).join("style_catalog.rs");
    fs::write(dest, out).expect("write style_catalog.rs");
}
