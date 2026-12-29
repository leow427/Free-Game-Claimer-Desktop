//! Lootnap in its container (docs/container.md). Its main window is a web page there (src/web.rs), and the stores' windows are on a
//! desktop that nobody looks at: this finds them, so that the page can show the one that needs the user (page/web-news.ts).

use std::process::Command;

use serde::{Deserialize, Serialize};

/// Which of the image's own files (container/) this Lootnap needs: the web server's rules, the services, the libraries. Lootnap updates
/// itself in an image that stays as it is, so raise this and LOOTNAP_CONTAINER in container/Dockerfile together whenever Lootnap would
/// not work with the files from before. An older image then keeps the Lootnap it has, and says that there is a new one.
const FILES: u32 = 1;
/// The same for a thing Lootnap can do without: the web server lets computers in (docs/server.md). So only that one asks for a newer image.
#[cfg(any(unix, test))]
const FILES_FOR_COMPUTERS: u32 = 2;

/// Said by container/Dockerfile.
pub fn is_inside() -> bool {
    std::env::var_os("LOOTNAP_CONTAINER").is_some()
}

/// Whether the image around this Lootnap lacks what it needs.
pub fn is_image_too_old() -> bool {
    std::env::var("LOOTNAP_CONTAINER").is_ok_and(|files| lacks_files(&files, FILES))
}

#[cfg(unix)]
pub fn is_image_too_old_for_computers() -> bool {
    std::env::var("LOOTNAP_CONTAINER").is_ok_and(|files| lacks_files(&files, FILES_FOR_COMPUTERS))
}

fn lacks_files(files: &str, needed: u32) -> bool {
    files.parse::<u32>().map_or(true, |files| files < needed)
}

/// How the title of a claim run's window starts while it needs nobody.
const WORKING: &str = "Lootnap: ";

pub fn working_title(host: &str) -> String {
    format!("{WORKING}{host}")
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct StoreWindow {
    pub id: String,
    pub title: String,
    pub needs_user: bool,
}

/// The one in front comes last.
pub fn store_windows() -> Vec<StoreWindow> {
    let title_of = |id: &String| title(&output("xprop", &["-id", id, "_NET_WM_NAME"]));
    let windows = ids(&output("xprop", &["-root", "_NET_CLIENT_LIST_STACKING"])).into_iter();
    // One without a title has just been closed.
    windows.filter_map(|id| title_of(&id).map(|title| StoreWindow { needs_user: !title.starts_with(WORKING), id, title })).collect()
}

/// As a click on a title bar's cross does, which they have none of. `id`: from `store_windows`.
pub fn close(id: &str) {
    output("wmctrl", &["-i", "-c", id]);
}

fn output(program: &str, args: &[&str]) -> String {
    let output = Command::new(program).args(args).output();
    output.map(|output| String::from_utf8_lossy(&output.stdout).into_owned()).unwrap_or_default()
}

/// From `_NET_CLIENT_LIST_STACKING(WINDOW): window id # 0x1a00003, 0x1c00003`.
fn ids(line: &str) -> Vec<String> {
    let ids = line.split_once('#').map_or("", |(_, ids)| ids).split(',').map(str::trim);
    ids.filter(|id| id.starts_with("0x") && *id != "0x0").map(String::from).collect()
}

/// From `_NET_WM_NAME(UTF8_STRING) = "a \"title\""`.
fn title(line: &str) -> Option<String> {
    let quoted = line.trim_end().split_once(" = \"")?.1.strip_suffix('"')?;
    Some(quoted.replace("\\\"", "\"").replace("\\\\", "\\"))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_desktops_windows_are_read_from_what_xprop_prints() {
        assert_eq!(ids("_NET_CLIENT_LIST_STACKING(WINDOW): window id # 0x1a00003, 0x1c00003\n"), ["0x1a00003", "0x1c00003"]);
        for none in ["_NET_CLIENT_LIST_STACKING(WINDOW): window id # \n", "_NET_CLIENT_LIST_STACKING:  not found.\n", "", "window id # 0x0"] {
            assert!(ids(none).is_empty(), "{none}");
        }
        let line = "_NET_WM_NAME(UTF8_STRING) = \"store.epicgames.com - tick \\\"Remember me\\\"\"\n";
        assert_eq!(title(line).unwrap(), "store.epicgames.com - tick \"Remember me\"");
        assert_eq!(title("_NET_WM_NAME:  not found.\n"), None);
    }

    #[test]
    fn an_older_image_lacks_what_this_lootnap_needs() {
        for needed in [FILES, FILES_FOR_COMPUTERS] {
            assert!(!lacks_files(&needed.to_string(), needed) && !lacks_files(&(needed + 1).to_string(), needed));
            assert!(lacks_files(&(needed - 1).to_string(), needed) && lacks_files("true", needed));
        }
        let own = format!("LOOTNAP_CONTAINER={}", FILES.max(FILES_FOR_COMPUTERS));
        assert!(include_str!("../container/Dockerfile").split_whitespace().any(|word| word == own), "the image of this very Lootnap");
    }

    #[test]
    fn a_claims_window_needs_nobody_until_it_says_so() {
        assert!(working_title("store.epicgames.com").starts_with(WORKING));
    }
}
