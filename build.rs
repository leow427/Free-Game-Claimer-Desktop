use std::path::Path;

// The page bundles are built by npm, not cargo; without them there is nothing to claim with.
const BUNDLE_FILES: [&str; 5] =
    ["dist/background.js", "dist/content.js", "dist/content-capture.js", "dist/frame.js", "dist/upstream.json"];

fn main() {
    for file in BUNDLE_FILES {
        println!("cargo:rerun-if-changed={file}");
        if !Path::new(file).exists() {
            panic!("\n\n{file} is missing. Build the page bundles first:\n\n    npm ci && npm run bundle\n\n");
        }
    }
    #[cfg(target_os = "macos")]
    println!("cargo:rustc-link-lib=framework=CoreGraphics");
    tauri_build::build()
}
