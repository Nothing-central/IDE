//! Embed every project template manifest under `ide/templates/`.
//!
//! Adding a template needs only a new manifest file. This build script
//! regenerates the include list when the templates directory changes.

use std::path::PathBuf;

fn main() {
    println!("cargo:rerun-if-changed=templates");
    let manifest_dir = PathBuf::from(std::env::var("CARGO_MANIFEST_DIR").unwrap());
    let templates_dir = manifest_dir.join("templates");
    let mut entries: Vec<PathBuf> = std::fs::read_dir(&templates_dir)
        .map(|read| {
            read.filter_map(|entry| entry.ok())
                .map(|entry| entry.path())
                .filter(|path| {
                    path.extension()
                        .and_then(|ext| ext.to_str())
                        .is_some_and(|ext| ext == "json")
                })
                .collect()
        })
        .unwrap_or_default();
    entries.sort();
    let mut code = String::from("pub const MANIFEST_SOURCES: &[(&str, &str)] = &[\n");
    for path in entries {
        println!("cargo:rerun-if-changed={}", path.display());
        let name = path
            .file_name()
            .map(|name| name.to_string_lossy().to_string())
            .unwrap_or_default();
        let path_literal = path.to_string_lossy().replace('\\', "\\\\");
        let name_literal = name.replace('"', "\\\"");
        code.push_str(&format!(
            "    (\"{name_literal}\", include_str!(\"{path_literal}\")),\n"
        ));
    }
    code.push_str("];\n");
    let out_dir = PathBuf::from(std::env::var("OUT_DIR").unwrap());
    std::fs::write(out_dir.join("templates_generated.rs"), code).unwrap();
}
