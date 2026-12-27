//! Lootnap was called FGCD up to 0.1.1. That one asks a program of this name for its version once it has updated itself to
//! Lootnap, and then starts it. This starts Lootnap in its place; src/old_name.rs does the rest.
#![cfg_attr(windows, windows_subsystem = "windows")]

use std::process::{Command, exit};

fn main() {
    let program = std::env::current_exe().map(|exe| exe.with_file_name(format!("lootnap{}", std::env::consts::EXE_SUFFIX)));
    let args: Vec<_> = std::env::args_os().skip(1).collect();
    let error = match program {
        Ok(program) => start(Command::new(program).args(&args), args.first().is_none_or(|first| first.to_string_lossy().starts_with("--"))),
        Err(error) => error,
    };
    eprintln!("fgcd: cannot start Lootnap: {error}");
    exit(1)
}

/// Comes back only if that failed. `is_tray`: it goes on for as long as the user is logged in.
#[cfg(unix)]
fn start(lootnap: &mut Command, _is_tray: bool) -> std::io::Error {
    std::os::unix::process::CommandExt::exec(lootnap)
}

/// Windows cannot put a program in another one's place. What is no tray gets asked something, so its exit code counts.
#[cfg(windows)]
fn start(lootnap: &mut Command, is_tray: bool) -> std::io::Error {
    match lootnap.spawn().and_then(|mut started| if is_tray { Ok(0) } else { started.wait().map(|status| status.code().unwrap_or(1)) }) {
        Ok(code) => exit(code),
        Err(error) => error,
    }
}
