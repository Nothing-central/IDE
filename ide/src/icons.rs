//! Material Icon Theme lookup and rasterization.
//!
//! Uses the real PKief.material-icon-theme index (vendored under
//! `ide/assets/material-icons`) to map file and folder names to SVG icons.
//! SVGs are rasterized with `resvg` once per pixel size and cached as egui
//! textures. Rasterization is lazy and HiDPI-aware. Missing or broken assets
//! log a warning and return `None`; callers draw a built-in fallback icon.

use eframe::egui::{self, TextureHandle, TextureOptions};
use serde::Deserialize;
use std::collections::{HashMap, HashSet};
use std::path::{Path, PathBuf};
use std::sync::OnceLock;

const INDEX_JSON: &str = include_str!("../assets/material-icons/material-icons.json");

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
struct IconDefinition {
    icon_path: String,
}

#[derive(Debug, Default, Deserialize)]
#[serde(rename_all = "camelCase", default)]
struct LightSection {
    file_extensions: HashMap<String, String>,
    file_names: HashMap<String, String>,
    language_ids: HashMap<String, String>,
    folder_names: HashMap<String, String>,
    folder_names_expanded: HashMap<String, String>,
    root_folder_names: HashMap<String, String>,
    root_folder_names_expanded: HashMap<String, String>,
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
struct RawIndex {
    icon_definitions: HashMap<String, IconDefinition>,
    #[serde(default)]
    file_names: HashMap<String, String>,
    #[serde(default)]
    file_extensions: HashMap<String, String>,
    #[serde(default)]
    folder_names: HashMap<String, String>,
    #[serde(default)]
    folder_names_expanded: HashMap<String, String>,
    #[serde(default)]
    language_ids: HashMap<String, String>,
    #[serde(default)]
    root_folder_names: HashMap<String, String>,
    #[serde(default)]
    root_folder_names_expanded: HashMap<String, String>,
    #[serde(default)]
    light: Option<LightSection>,
    file: String,
    folder: String,
    folder_expanded: String,
    root_folder: String,
    root_folder_expanded: String,
}

/// Pre-resolved lookup index.
struct Index {
    defs: HashMap<String, String>,
    file_names: HashMap<String, String>,
    file_names_lower: HashMap<String, String>,
    file_extensions: HashMap<String, String>,
    file_extensions_lower: HashMap<String, String>,
    language_ids: HashMap<String, String>,
    language_ids_lower: HashMap<String, String>,
    folder_names: HashMap<String, String>,
    folder_names_lower: HashMap<String, String>,
    folder_names_expanded: HashMap<String, String>,
    folder_names_expanded_lower: HashMap<String, String>,
    root_folder_names: HashMap<String, String>,
    root_folder_names_lower: HashMap<String, String>,
    root_folder_names_expanded: HashMap<String, String>,
    root_folder_names_expanded_lower: HashMap<String, String>,
    light: LightSection,
    file_default: String,
    folder_default: String,
    folder_expanded_default: String,
    root_folder_default: String,
    root_folder_expanded_default: String,
}

fn lower_map(map: &HashMap<String, String>) -> HashMap<String, String> {
    map.iter()
        .map(|(key, value)| (key.to_ascii_lowercase(), value.clone()))
        .collect()
}

/// Normalize an `iconPath` from the index (`./../icons/x.svg`) to a path
/// relative to the vendored assets directory (`icons/x.svg`).
fn normalize_icon_path(path: &str) -> Option<String> {
    // `iconPath` values are relative to the extension's `dist/` directory, so
    // `./../icons/toml.svg` resolves to `icons/toml.svg` under our assets dir.
    let path = path.trim().replace('\\', "/");
    let path = path.trim_start_matches("./");
    let path = path.strip_prefix("../").unwrap_or(path);
    let mut parts: Vec<&str> = Vec::new();
    for part in path.split('/') {
        match part {
            "" | "." => {}
            ".." => {
                parts.pop()?;
            }
            other => parts.push(other),
        }
    }
    if parts.is_empty() {
        None
    } else {
        Some(parts.join("/"))
    }
}

fn index() -> Option<&'static Index> {
    static INDEX: OnceLock<Option<Index>> = OnceLock::new();
    INDEX
        .get_or_init(|| {
            let raw: RawIndex = match serde_json::from_str(INDEX_JSON) {
                Ok(raw) => raw,
                Err(error) => {
                    eprintln!("material icon warning: could not parse material-icons.json: {error}");
                    return None;
                }
            };
            let mut defs = HashMap::new();
            for (name, definition) in &raw.icon_definitions {
                if let Some(path) = normalize_icon_path(&definition.icon_path) {
                    defs.insert(name.clone(), path);
                }
            }
            let light = raw.light.unwrap_or_default();
            let light_file_names = light.file_names.clone();
            let light_file_extensions = light.file_extensions.clone();
            let light_language_ids = light.language_ids.clone();
            let light_folder_names = light.folder_names.clone();
            let light_folder_names_expanded = light.folder_names_expanded.clone();
            let light_root_folder_names = light.root_folder_names.clone();
            let light_root_folder_names_expanded = light.root_folder_names_expanded.clone();
            let mut file_names = raw.file_names;
            for (key, value) in &light_file_names {
                file_names.entry(key.clone()).or_insert_with(|| value.clone());
            }
            let mut file_extensions = raw.file_extensions;
            for (key, value) in &light_file_extensions {
                file_extensions
                    .entry(key.clone())
                    .or_insert_with(|| value.clone());
            }
            let mut language_ids = raw.language_ids;
            for (key, value) in &light_language_ids {
                language_ids.entry(key.clone()).or_insert_with(|| value.clone());
            }
            let mut folder_names = raw.folder_names;
            for (key, value) in &light_folder_names {
                folder_names.entry(key.clone()).or_insert_with(|| value.clone());
            }
            let mut folder_names_expanded = raw.folder_names_expanded;
            for (key, value) in &light_folder_names_expanded {
                folder_names_expanded
                    .entry(key.clone())
                    .or_insert_with(|| value.clone());
            }
            let mut root_folder_names = raw.root_folder_names;
            for (key, value) in &light_root_folder_names {
                root_folder_names
                    .entry(key.clone())
                    .or_insert_with(|| value.clone());
            }
            let mut root_folder_names_expanded = raw.root_folder_names_expanded;
            for (key, value) in &light_root_folder_names_expanded {
                root_folder_names_expanded
                    .entry(key.clone())
                    .or_insert_with(|| value.clone());
            }
            let file_default = defs
                .get(&raw.file)
                .cloned()
                .unwrap_or_else(|| "icons/file.svg".to_string());
            let folder_default = defs
                .get(&raw.folder)
                .cloned()
                .unwrap_or_else(|| "icons/folder.svg".to_string());
            let folder_expanded_default = defs
                .get(&raw.folder_expanded)
                .cloned()
                .unwrap_or_else(|| "icons/folder-open.svg".to_string());
            let root_folder_default = defs
                .get(&raw.root_folder)
                .cloned()
                .unwrap_or_else(|| folder_default.clone());
            let root_folder_expanded_default = defs
                .get(&raw.root_folder_expanded)
                .cloned()
                .unwrap_or_else(|| folder_expanded_default.clone());
            Some(Index {
                defs,
                file_names_lower: lower_map(&file_names),
                file_names,
                file_extensions_lower: lower_map(&file_extensions),
                file_extensions,
                language_ids_lower: lower_map(&language_ids),
                language_ids,
                folder_names_lower: lower_map(&folder_names),
                folder_names,
                folder_names_expanded_lower: lower_map(&folder_names_expanded),
                folder_names_expanded,
                root_folder_names_lower: lower_map(&root_folder_names),
                root_folder_names,
                root_folder_names_expanded_lower: lower_map(&root_folder_names_expanded),
                root_folder_names_expanded,
                light: LightSection {
                    file_extensions: light_file_extensions,
                    file_names: light_file_names,
                    language_ids: light_language_ids,
                    folder_names: light_folder_names,
                    folder_names_expanded: light_folder_names_expanded,
                    root_folder_names: light_root_folder_names,
                    root_folder_names_expanded: light_root_folder_names_expanded,
                },
                file_default,
                folder_default,
                folder_expanded_default,
                root_folder_default,
                root_folder_expanded_default,
            })
        })
        .as_ref()
}

fn map_lookup(
    light: bool,
    light_map: &HashMap<String, String>,
    map: &HashMap<String, String>,
    lower_map: &HashMap<String, String>,
    key: &str,
) -> Option<String> {
    if light {
        if let Some(value) = light_map.get(key) {
            return Some(value.clone());
        }
        let lower = key.to_ascii_lowercase();
        if let Some(value) = light_map
            .iter()
            .find(|(k, _)| k.eq_ignore_ascii_case(&lower))
            .map(|(_, v)| v.clone())
        {
            return Some(value);
        }
    }
    map.get(key)
        .cloned()
        .or_else(|| lower_map.get(&key.to_ascii_lowercase()).cloned())
}

fn resolve(idx: &Index, icon_name: &str) -> Option<String> {
    idx.defs.get(icon_name).cloned()
}

/// Lookup a file icon path relative to the assets directory.
///
/// Order: exact fileName -> longest matching fileExtension (e.g. `test.ts`
/// before `ts`) -> languageId -> default file icon. Light overrides from the
/// index are used when `light` is true.
pub fn lookup_file(name: &str, language_id: Option<&str>, light: bool) -> Option<String> {
    let idx = index()?;
    if let Some(icon) = map_lookup(
        light,
        &idx.light.file_names,
        &idx.file_names,
        &idx.file_names_lower,
        name,
    ) {
        if let Some(path) = resolve(idx, &icon) {
            return Some(path);
        }
    }
    let lower = name.to_ascii_lowercase();
    for (position, ch) in lower.char_indices() {
        if ch != '.' {
            continue;
        }
        let extension = &lower[position + 1..];
        if extension.is_empty() {
            continue;
        }
        let found = if light {
            idx.light
                .file_extensions
                .iter()
                .find(|(key, _)| key.eq_ignore_ascii_case(extension))
                .map(|(_, value)| value.clone())
        } else {
            None
        };
        let icon = found.or_else(|| {
            idx.file_extensions
                .get(extension)
                .cloned()
                .or_else(|| idx.file_extensions_lower.get(extension).cloned())
        });
        if let Some(icon) = icon {
            if let Some(path) = resolve(idx, &icon) {
                return Some(path);
            }
        }
    }
    if let Some(language_id) = language_id {
        if let Some(icon) = map_lookup(
            light,
            &idx.light.language_ids,
            &idx.language_ids,
            &idx.language_ids_lower,
            language_id,
        ) {
            if let Some(path) = resolve(idx, &icon) {
                return Some(path);
            }
        }
    }
    Some(idx.file_default.clone())
}

/// Lookup a folder icon path relative to the assets directory.
pub fn lookup_folder(name: &str, expanded: bool, root: bool, light: bool) -> Option<String> {
    let idx = index()?;
    if root {
        let icon = if expanded {
            map_lookup(
                light,
                &idx.light.root_folder_names_expanded,
                &idx.root_folder_names_expanded,
                &idx.root_folder_names_expanded_lower,
                name,
            )
        } else {
            map_lookup(
                light,
                &idx.light.root_folder_names,
                &idx.root_folder_names,
                &idx.root_folder_names_lower,
                name,
            )
        };
        return Some(
            icon.and_then(|icon| resolve(idx, &icon))
                .unwrap_or_else(|| {
                    if expanded {
                        idx.root_folder_expanded_default.clone()
                    } else {
                        idx.root_folder_default.clone()
                    }
                }),
        );
    }
    let icon = if expanded {
        map_lookup(
            light,
            &idx.light.folder_names_expanded,
            &idx.folder_names_expanded,
            &idx.folder_names_expanded_lower,
            name,
        )
    } else {
        map_lookup(
            light,
            &idx.light.folder_names,
            &idx.folder_names,
            &idx.folder_names_lower,
            name,
        )
    };
    Some(
        icon.and_then(|icon| resolve(idx, &icon))
            .unwrap_or_else(|| {
                if expanded {
                    idx.folder_expanded_default.clone()
                } else {
                    idx.folder_default.clone()
                }
            }),
    )
}

/// Lookup by icon definition name (used by template manifests).
pub fn lookup_definition(name: &str, light: bool) -> Option<String> {
    let idx = index()?;
    let candidate = if light { format!("{name}_light") } else { name.to_string() };
    if light {
        if let Some(path) = resolve(idx, &candidate) {
            return Some(path);
        }
    }
    resolve(idx, name).or_else(|| Some(idx.file_default.clone()))
}

fn assets_dir() -> Option<PathBuf> {
    if let Ok(dir) = std::env::var("IDE_MATERIAL_ICONS_DIR") {
        let path = PathBuf::from(dir);
        if path.is_dir() {
            return Some(path);
        }
    }
    let manifest = Path::new(env!("CARGO_MANIFEST_DIR")).join("assets/material-icons");
    if manifest.is_dir() {
        return Some(manifest);
    }
    if let Ok(exe) = std::env::current_exe() {
        if let Some(parent) = exe.parent() {
            let candidate = parent.join("assets/material-icons");
            if candidate.is_dir() {
                return Some(candidate);
            }
            if let Some(grand) = parent.parent() {
                let candidate = grand.join("assets/material-icons");
                if candidate.is_dir() {
                    return Some(candidate);
                }
            }
        }
    }
    None
}

fn rasterize(ctx: &egui::Context, icon_path: &str, pixels: u32) -> Result<TextureHandle, String> {
    let dir = assets_dir().ok_or_else(|| "material icon assets directory not found".to_string())?;
    let file = dir.join(icon_path);
    let data = std::fs::read(&file)
        .map_err(|error| format!("could not read {}: {error}", file.display()))?;
    let tree = resvg::usvg::Tree::from_data(&data, &resvg::usvg::Options::default())
        .map_err(|error| format!("could not parse SVG: {error}"))?;
    let size = tree.size();
    let width = pixels.max(1);
    let height = ((pixels as f32) * size.height() / size.width().max(0.001))
        .round()
        .max(1.0) as u32;
    let mut pixmap = resvg::tiny_skia::Pixmap::new(width, height)
        .ok_or_else(|| "could not allocate icon pixmap".to_string())?;
    let sx = width as f32 / size.width().max(0.001);
    let sy = height as f32 / size.height().max(0.001);
    resvg::render(
        &tree,
        resvg::tiny_skia::Transform::from_scale(sx, sy),
        &mut pixmap.as_mut(),
    );
    let image = egui::ColorImage::from_rgba_premultiplied(
        [width as usize, height as usize],
        pixmap.data(),
    );
    Ok(ctx.load_texture(
        format!("material-icon:{icon_path}:{width}x{height}"),
        image,
        TextureOptions::LINEAR,
    ))
}

/// Texture cache keyed by icon path and pixel size.
#[derive(Default)]
pub struct IconCache {
    textures: HashMap<(String, u32), TextureHandle>,
    warned: HashSet<String>,
}

impl IconCache {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn texture(
        &mut self,
        ctx: &egui::Context,
        icon_path: &str,
        logical_size: f32,
    ) -> Option<TextureHandle> {
        let ppp = ctx.pixels_per_point().clamp(1.0, 4.0);
        let pixels = ((logical_size * ppp).round() as u32).clamp(8, 256);
        let key = (icon_path.to_string(), pixels);
        if let Some(texture) = self.textures.get(&key) {
            return Some(texture.clone());
        }
        match rasterize(ctx, icon_path, pixels) {
            Ok(texture) => {
                self.textures.insert(key, texture.clone());
                Some(texture)
            }
            Err(error) => {
                if self.warned.insert(icon_path.to_string()) {
                    eprintln!("material icon warning: {icon_path}: {error}");
                }
                None
            }
        }
    }

    pub fn file_icon(
        &mut self,
        ctx: &egui::Context,
        name: &str,
        light: bool,
        size: f32,
    ) -> Option<TextureHandle> {
        let path = lookup_file(name, None, light)?;
        self.texture(ctx, &path, size)
    }

    pub fn folder_icon(
        &mut self,
        ctx: &egui::Context,
        name: &str,
        expanded: bool,
        root: bool,
        light: bool,
        size: f32,
    ) -> Option<TextureHandle> {
        let path = lookup_folder(name, expanded, root, light)?;
        self.texture(ctx, &path, size)
    }

    pub fn definition_icon(
        &mut self,
        ctx: &egui::Context,
        definition: &str,
        light: bool,
        size: f32,
    ) -> Option<TextureHandle> {
        let path = lookup_definition(definition, light)?;
        self.texture(ctx, &path, size)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn file_lookup_covers_required_names() {
        for name in [
            "main.rs",
            "app.ts",
            "page.tsx",
            "package.json",
            "Cargo.toml",
            "README.md",
            ".gitignore",
            "next.config.js",
        ] {
            let path = lookup_file(name, None, false).expect("icon path");
            assert!(
                assets_dir().unwrap().join(&path).is_file(),
                "{name} -> {path} is not a vendored file"
            );
        }
    }

    #[test]
    fn folder_lookup_covers_src_node_modules_and_root() {
        for (name, expanded, root) in [
            ("src", false, false),
            ("node_modules", false, false),
            ("project", true, true),
        ] {
            let path = lookup_folder(name, expanded, root, false).expect("folder path");
            assert!(
                assets_dir().unwrap().join(&path).is_file(),
                "{name} -> {path} is not a vendored file"
            );
        }
    }

    #[test]
    fn longest_extension_wins_over_shorter_one() {
        let with_spec = lookup_file("component.test.ts", None, false).unwrap();
        let plain = lookup_file("component.ts", None, false).unwrap();
        let js = lookup_file("component.test.js", None, false).unwrap();
        assert_ne!(with_spec, js);
        assert!(plain.ends_with("typescript.svg") || plain.contains("ts"), "plain ts -> {plain}");
        assert!(assets_dir().unwrap().join(&with_spec).is_file());
        assert!(assets_dir().unwrap().join(&js).is_file());
    }

    #[test]
    fn light_overrides_some_icons() {
        let dark = lookup_file("data.toml", None, false).unwrap();
        let light = lookup_file("data.toml", None, true).unwrap();
        assert_ne!(dark, light, "toml should use the light override");
        assert!(light.contains("_light"), "light override path: {light}");
        assert!(assets_dir().unwrap().join(&light).is_file());
        let dark_folder = lookup_folder("src", false, false, false).unwrap();
        let light_folder = lookup_folder("src", false, false, true).unwrap();
        assert!(assets_dir().unwrap().join(&dark_folder).is_file());
        assert!(assets_dir().unwrap().join(&light_folder).is_file());
    }

    #[test]
    fn fallback_file_icon_is_default() {
        let unknown = lookup_file("something.unknownext", None, false).unwrap();
        let normal = lookup_file("something.txt", None, false).unwrap();
        assert!(assets_dir().unwrap().join(&unknown).is_file());
        assert!(assets_dir().unwrap().join(&normal).is_file());
        assert!(unknown.contains("file") || unknown == normal);
    }

    #[test]
    fn rasterizes_and_caches_icon_textures() {
        let ctx = egui::Context::default();
        let mut cache = IconCache::new();
        let path = lookup_file("main.rs", None, false).unwrap();
        let first = cache.texture(&ctx, &path, 16.0).expect("texture");
        let second = cache.texture(&ctx, &path, 16.0).expect("cached texture");
        assert_eq!(first.id(), second.id());
        assert_eq!(cache.textures.len(), 1);
    }
}
