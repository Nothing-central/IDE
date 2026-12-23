//! Embed every project template under `ide/templates/`.
//!
//! Two manifest forms are supported:
//! - `templates/<name>.json` (single-file manifest, optional inline files)
//! - `templates/<id>/template.json` plus `templates/<id>/files/**`
//!
//! Adding a template needs only files under `templates/`. This build script
//! regenerates the include lists when the templates directory changes.

use std::path::{Path, PathBuf};

fn rust_string(value: &str) -> String {
    value.replace('\\', "\\\\").replace('"', "\\\"")
}

fn collect_files(root: &Path, dir: &Path, out: &mut Vec<(String, PathBuf)>) {
    let Ok(read) = std::fs::read_dir(dir) else {
        return;
    };
    for entry in read.flatten() {
        let path = entry.path();
        if path.is_dir() {
            collect_files(root, &path, out);
        } else if path.is_file() {
            let Ok(relative) = path.strip_prefix(root) else {
                continue;
            };
            let relative = relative
                .components()
                .map(|part| part.as_os_str().to_string_lossy().to_string())
                .collect::<Vec<_>>()
                .join("/");
            out.push((relative, path));
        }
    }
}

fn main() {
    println!("cargo:rerun-if-changed=templates");
    let manifest_dir = PathBuf::from(std::env::var("CARGO_MANIFEST_DIR").unwrap());
    let templates_dir = manifest_dir.join("templates");
    let mut manifests: Vec<(String, PathBuf)> = Vec::new();
    let mut directory_templates: Vec<(String, PathBuf)> = Vec::new();
    if let Ok(read) = std::fs::read_dir(&templates_dir) {
        for entry in read.flatten() {
            let path = entry.path();
            if path.is_file() && path.extension().and_then(|ext| ext.to_str()) == Some("json") {
                let name = path
                    .file_name()
                    .map(|name| name.to_string_lossy().to_string())
                    .unwrap_or_default();
                manifests.push((name, path));
            } else if path.is_dir() {
                let manifest = path.join("template.json");
                if manifest.is_file() {
                    let id = path
                        .file_name()
                        .map(|name| name.to_string_lossy().to_string())
                        .unwrap_or_default();
                    manifests.push((format!("{id}/template.json"), manifest));
                    directory_templates.push((id, path.join("files")));
                }
            }
        }
    }
    manifests.sort_by(|a, b| a.0.cmp(&b.0));
    directory_templates.sort_by(|a, b| a.0.cmp(&b.0));

    let mut code = String::from("pub const MANIFEST_SOURCES: &[(&str, &str)] = &[\n");
    for (name, path) in &manifests {
        println!("cargo:rerun-if-changed={}", path.display());
        let path_literal = rust_string(&path.to_string_lossy());
        let name_literal = rust_string(name);
        code.push_str(&format!(
            "    (\"{name_literal}\", include_str!(\"{path_literal}\")),\n"
        ));
    }
    code.push_str("];\n\npub const DIR_FILE_SOURCES: &[(&str, &str, &str)] = &[\n");
    for (id, files_dir) in &directory_templates {
        println!("cargo:rerun-if-changed={}", files_dir.display());
        let mut files = Vec::new();
        collect_files(files_dir, files_dir, &mut files);
        files.sort_by(|a, b| a.0.cmp(&b.0));
        for (relative, path) in files {
            println!("cargo:rerun-if-changed={}", path.display());
            let id_literal = rust_string(id);
            let rel_literal = rust_string(&relative);
            let path_literal = rust_string(&path.to_string_lossy());
            code.push_str(&format!(
                "    (\"{id_literal}\", \"{rel_literal}\", include_str!(\"{path_literal}\")),\n"
            ));
        }
    }
    code.push_str("];\n");

    let out_dir = PathBuf::from(std::env::var("OUT_DIR").unwrap());
    std::fs::write(out_dir.join("templates_generated.rs"), code).unwrap();
}
