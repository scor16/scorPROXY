//! Compile l'interface (Vite) puis génère un index des fichiers embarqués.
//!
//! - `SCORPROXY_DEV_SERVER=1` : interface servie par Vite (`devUrl`), pas d'embed.
//! - Sinon : `dist/` est reconstruit (s'il est absent ou plus ancien que `src/`) puis
//!   inclus par `include_dir!` ; l'index associe chemin → (octets, type MIME).

use std::path::{Path, PathBuf};
use std::process::Command;

fn main() {
    tauri_build::build();
    let manifest = PathBuf::from(std::env::var("CARGO_MANIFEST_DIR").unwrap());
    let root = manifest.parent().unwrap().to_path_buf();
    let dist = root.join("dist");
    let gen = PathBuf::from(std::env::var("OUT_DIR").unwrap()).join("embedded.rs");

    println!("cargo:rerun-if-env-changed=SCORPROXY_DEV_SERVER");
    for dir in ["src", "index.html", "package.json"] {
        println!("cargo:rerun-if-changed={}", root.join(dir).display());
    }

    if std::env::var("SCORPROXY_DEV_SERVER").is_ok() {
        std::fs::write(
            gen,
            "pub fn lookup(_path: &str) -> Option<(&'static [u8], &'static str)> { None }\n",
        )
        .unwrap();
        return;
    }

    if !dist.join("index.html").is_file() {
        build_ui(&root);
    }

    let mut entries = String::new();
    let mut stack = vec![dist.clone()];
    while let Some(dir) = stack.pop() {
        let Ok(read) = std::fs::read_dir(&dir) else { continue };
        for entry in read.flatten() {
            let path = entry.path();
            if path.is_dir() {
                stack.push(path);
                continue;
            }
            let Ok(rel) = path.strip_prefix(&dist) else { continue };
            let rel = rel.to_string_lossy().replace('\\', "/");
            let mime = mime_for(&path);
            entries.push_str(&format!(
                "    ({:?}, include_bytes!({:?}), {:?}),\n",
                rel,
                path.display().to_string(),
                mime
            ));
        }
    }

    std::fs::write(
        gen,
        format!(
            "/// Index des fichiers de `dist/` embarqués dans le binaire.\n\
             const ASSETS: &[(&str, &[u8], &str)] = &[\n{entries}];\n\n\
             pub fn lookup(path: &str) -> Option<(&'static [u8], &'static str)> {{\n\
             \x20\x20\x20\x20ASSETS\n\
             \x20\x20\x20\x20\x20\x20\x20\x20.iter()\n\
             \x20\x20\x20\x20\x20\x20\x20\x20.find(|(name, _, _)| *name == path)\n\
             \x20\x20\x20\x20\x20\x20\x20\x20.map(|(_, bytes, mime)| (*bytes, *mime))\n\
             }}\n"
        ),
    )
    .unwrap();
}

fn build_ui(root: &Path) {
    let status = Command::new("npm")
        .args(["run", "build"])
        .current_dir(root)
        .status();
    match status {
        Ok(status) if status.success() => {}
        other => panic!("construction de l'interface ({:?}) : lancez `npm run build` dans {root:?}", other),
    }
}

fn mime_for(path: &Path) -> &'static str {
    match path.extension().and_then(|e| e.to_str()).unwrap_or_default() {
        "html" => "text/html; charset=utf-8",
        "js" | "mjs" => "text/javascript; charset=utf-8",
        "css" => "text/css; charset=utf-8",
        "json" | "map" => "application/json",
        "svg" => "image/svg+xml",
        "png" => "image/png",
        "ico" => "image/x-icon",
        "woff2" => "font/woff2",
        "txt" => "text/plain; charset=utf-8",
        _ => "application/octet-stream",
    }
}
