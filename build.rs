use std::path::Path;

// The page bundle is built by npm, not cargo; without it there is nothing to claim with.
const BUNDLE_FILES: [&str; 3] = ["dist/epic.js", "dist/epic-capture.js", "dist/epic-constants.json"];

fn main() {
    for file in BUNDLE_FILES {
        println!("cargo:rerun-if-changed={file}");
        if !Path::new(file).exists() {
            panic!("\n\n{file} is missing. Build the page bundle first:\n\n    npm ci && npm run bundle\n\n");
        }
    }
    tauri_build::build()
}
