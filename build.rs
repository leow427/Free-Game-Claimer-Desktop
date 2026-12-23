use std::fs;
use std::path::{Path, PathBuf};
use std::time::SystemTime;

// The page bundles are built by npm, not cargo; without them there is nothing to claim with.
const BUNDLE_FILES: [&str; 9] = [
    "dist/background.js",
    "dist/content.js",
    "dist/content-capture.js",
    "dist/frame.js",
    "dist/window.js",
    "dist/window.css",
    "dist/schedule.js",
    "dist/logo.svg",
    "dist/upstream.json",
];
/// What scripts/bundle.mjs reads.
const BUNDLE_SOURCES: [&str; 8] = [
    "page",
    "icons/icon.svg",
    "scripts",
    "package.json",
    "package-lock.json",
    "upstream/wxt-dev-wxt/package.json",
    "upstream/wxt-dev-wxt/entrypoints",
    "upstream/wxt-dev-wxt/public/_locales/en/messages.json",
];
/// Upstream's tests are not bundled.
const NOT_BUNDLED: &str = "tests";

fn main() {
    for file in BUNDLE_FILES {
        println!("cargo:rerun-if-changed={file}");
        if !Path::new(file).exists() {
            stop(&format!("{file} is missing"));
        }
    }
    let bundled_at = modified(Path::new("dist/upstream.json"));
    for source in BUNDLE_SOURCES {
        println!("cargo:rerun-if-changed={source}");
        if let Some(newer) = newer_file(Path::new(source), bundled_at) {
            stop(&format!("dist/ is older than {}", newer.display()));
        }
    }
    // The target's, unlike cfg! here, which is the building machine's.
    if std::env::var("CARGO_CFG_TARGET_OS").is_ok_and(|os| os == "macos") {
        println!("cargo:rustc-link-lib=framework=CoreGraphics");
    }
    tauri_build::build()
}

fn stop(reason: &str) -> ! {
    panic!("\n\n{reason}. Build the page bundles first:\n\n    npm ci && npm run bundle\n\n");
}

fn modified(path: &Path) -> SystemTime {
    fs::metadata(path).and_then(|data| data.modified()).unwrap_or_else(|error| panic!("{}: {error}", path.display()))
}

fn newer_file(path: &Path, than: SystemTime) -> Option<PathBuf> {
    let name = path.file_name()?.to_str()?;
    if name.starts_with('.') || name.contains(".test.") || name == NOT_BUNDLED {
        return None;
    }
    if !path.is_dir() {
        return (modified(path) > than).then(|| path.into());
    }
    fs::read_dir(path).expect("a source directory is readable").find_map(|entry| newer_file(&entry.ok()?.path(), than))
}
