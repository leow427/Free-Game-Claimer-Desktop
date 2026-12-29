//! Linux: the package's program belongs to root, and Lootnap never asks for a password. So the new version's package is
//! unpacked into Lootnap's data folder, and the package's program hands over to the newest version there whenever it starts.

use std::fs::{self, File};
use std::io;
use std::os::unix::process::CommandExt;
use std::path::{Path, PathBuf};
use std::process::Command;

use semver::Version;
use tauri::utils::config::BundleType;
use tauri::utils::platform::bundle_type;
use tauri_plugin_updater::Update;

use crate::container;

/// In the data folder, with a folder for each version.
const VERSIONS: &str = "versions";
/// Within the package.
const PROGRAM: &str = "usr/bin/lootnap";
const OWN: &str = env!("CARGO_PKG_VERSION");
/// Names the package's program to the version it handed over to.
const PACKAGED: &str = "LOOTNAP_PACKAGED";

/// Not for a build that is in no package. The container's image has one, and takes the package's place there; with a data folder
/// of its own it is only being tested.
pub fn is_installed() -> bool {
    bundle_type() == Some(BundleType::Deb) || container::is_inside() && std::env::var_os("LOOTNAP_DATA_DIR").is_none()
}

/// The program to start and to name in Start at login: it stays where it is, and knows the newest version.
pub fn packaged() -> Option<PathBuf> {
    std::env::var_os(PACKAGED).or_else(|| std::env::var_os(crate::old_name::PACKAGED)).map(PathBuf::from)
}

/// Goes on as the newest version, if that is not this one. Comes back if there is none or it does not start, as when the
/// system has lost a library that only it needs.
// shortcut: a running Lootnap that was handed over to does not see that a newer package was installed by hand, until it is
// started again. Watch the package's program too if that bothers someone.
pub fn hand_over(data_dir: &Path) {
    if !is_installed() {
        return;
    }
    let Some((version, program)) = newest(&data_dir.join(VERSIONS), OWN) else {
        return;
    };
    // Also, two programs that each take the other for the newer one would go on for ever.
    if !super::starts_as(&program, &version) {
        return eprintln!("lootnap: {} does not start", program.display());
    }
    let Ok(packaged) = super::own_exe() else {
        return;
    };
    let error = Command::new(&program).args(std::env::args_os().skip(1)).env(PACKAGED, packaged).exec();
    eprintln!("lootnap: cannot start {}: {error}", program.display());
}

/// The newest version in `versions` that is newer than `own`, and its program.
fn newest(versions: &Path, own: &str) -> Option<(String, PathBuf)> {
    let own = Version::parse(own).ok()?;
    let newest = found(versions).filter(|version| *version > own).max()?.to_string();
    let program = versions.join(&newest).join(PROGRAM);
    Some((newest, program))
}

fn found(versions: &Path) -> impl Iterator<Item = Version> {
    fs::read_dir(versions).into_iter().flatten().filter_map(|entry| Version::parse(entry.ok()?.file_name().to_str()?).ok())
}

pub fn install(update: &Update, file: &[u8], data_dir: &Path) -> Result<(), &'static str> {
    put(file, &update.version, &data_dir.join(VERSIONS)).map_err(|error| {
        eprintln!("lootnap: cannot install the update: {error}");
        "the new version could not be put in place"
    })
}

fn put(package: &[u8], version: &str, versions: &Path) -> io::Result<()> {
    // No version's name, so it is never started from there.
    let unpacked = versions.join("unpacked");
    let _ = fs::remove_dir_all(&unpacked);
    fs::create_dir_all(&unpacked)?;
    let file = versions.join("package.deb");
    fs::write(&file, package)?;
    let mut unpacking = Command::new("dpkg-deb").arg("--extract").args([&file, &unpacked]).spawn()?;
    let status = super::wait(&mut unpacking, super::STEP_LIMIT)?;
    fs::remove_file(&file)?;
    if !status.success() {
        return Err(io::Error::other(format!("dpkg-deb ended with {status}")));
    }
    // It may need a library that only a package manager brings.
    if !super::starts_as(&unpacked.join(PROGRAM), version) {
        fs::remove_dir_all(&unpacked)?;
        return Err(io::Error::other("it does not start"));
    }
    // Or a power cut could leave an empty program under the new name.
    File::open(unpacked.join(PROGRAM))?.sync_all()?;
    let place = versions.join(version);
    let _ = fs::remove_dir_all(&place);
    fs::rename(unpacked, place)
}

/// Removes the versions before this one, unless this is a build that is in no package: they are the installed Lootnap's.
pub fn clean_up(data_dir: &Path) {
    if is_installed() {
        remove_older(&data_dir.join(VERSIONS), OWN);
    }
}

fn remove_older(versions: &Path, own: &str) {
    let own = Version::parse(own).expect("cargo checks the version");
    for version in found(versions).filter(|version| *version < own) {
        let _ = fs::remove_dir_all(versions.join(version.to_string()));
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn scratch(name: &str) -> PathBuf {
        let folder = std::env::temp_dir().join(format!("lootnap-{name}-test-{}", std::process::id()));
        let _ = fs::remove_dir_all(&folder);
        fs::create_dir_all(&folder).unwrap();
        folder
    }

    /// A package whose program does `script`.
    fn package(folder: &Path, script: &str) -> Vec<u8> {
        use std::os::unix::fs::PermissionsExt;
        let root = folder.join("root");
        let program = root.join(PROGRAM);
        fs::create_dir_all(program.parent().unwrap()).unwrap();
        fs::create_dir_all(root.join("DEBIAN")).unwrap();
        fs::write(&program, format!("#!/bin/sh\n{script}\n")).unwrap();
        fs::set_permissions(&program, fs::Permissions::from_mode(0o755)).unwrap();
        let control = "Package: lootnap-test\nVersion: 1\nArchitecture: all\nMaintainer: nobody\nDescription: none\n";
        fs::write(root.join("DEBIAN/control"), control).unwrap();
        let file = folder.join("made.deb");
        assert!(Command::new("dpkg-deb").arg("--build").args([&root, &file]).output().unwrap().status.success());
        fs::read(file).unwrap()
    }

    #[test]
    fn the_newest_version_is_started() {
        let versions = scratch("newest");
        assert_eq!(newest(&versions.join("nothing"), "0.1.0"), None);
        for name in ["0.2.0", "0.10.0", "0.9.0", "unpacked", "package.deb"] {
            fs::create_dir(versions.join(name)).unwrap();
        }
        assert_eq!(newest(&versions, "0.1.0"), Some(("0.10.0".into(), versions.join("0.10.0/usr/bin/lootnap"))));
        assert_eq!(newest(&versions, "0.10.0"), None, "it would start itself over and over");
        assert_eq!(newest(&versions, "1.0.0"), None, "a newer package was installed by hand");
        fs::remove_dir_all(versions).unwrap();
    }

    #[test]
    fn only_a_package_whose_program_starts_is_put_in_place() {
        let folder = scratch("put");
        let versions = folder.join("versions");
        let program = versions.join("9.0.0").join(PROGRAM);

        put(b"not a package", "9.0.0", &versions).unwrap_err();
        put(&package(&folder, "exit 127"), "9.0.0", &versions).unwrap_err();
        put(&package(&folder, "echo 8.0.0"), "9.0.0", &versions).unwrap_err();
        assert!(!program.exists());

        let good = package(&folder, r#"[ "$1" = version ] && echo 9.0.0"#);
        put(&good, "9.0.0", &versions).unwrap();
        assert_eq!(newest(&versions, "0.1.0"), Some(("9.0.0".into(), program)));
        put(&good, "9.0.0", &versions).unwrap();
        fs::remove_dir_all(folder).unwrap();
    }

    #[test]
    fn older_versions_are_removed() {
        let versions = scratch("older");
        for name in ["0.9.0", "0.10.0", "0.11.0", "unpacked"] {
            fs::create_dir(versions.join(name)).unwrap();
        }
        remove_older(&versions, "0.10.0");
        assert!(!versions.join("0.9.0").exists());
        for name in ["0.10.0", "0.11.0", "unpacked"] {
            assert!(versions.join(name).exists(), "{name}");
        }
        fs::remove_dir_all(versions).unwrap();
    }
}
