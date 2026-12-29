//! The container's desktop on its way to the connected computers (docs/server.md). The web server asks for a computer's key only as a
//! connection begins, and one lasts for days. So they all go through here, where they can be ended.

use std::io;
use std::net::Shutdown;
use std::os::unix::net::{UnixListener, UnixStream};
use std::sync::{Arc, Mutex, MutexGuard};
use std::time::{Duration, Instant};

/// Where the base image's desktop listens.
const DESKTOP: &str = "/tmp/vnc.sock";
/// After an end. The web server may have let the removed computer in a moment before, and that connection is still on its way here.
const CLOSED_FOR: Duration = Duration::from_secs(1);

#[derive(Default)]
pub struct Desktop {
    open: Mutex<Open>,
}

#[derive(Default)]
struct Open {
    viewers: Vec<Arc<UnixStream>>,
    ended_at: Option<Instant>,
}

impl Desktop {
    pub fn serve(&self, listener: &UnixListener) {
        std::thread::scope(|scope| {
            for viewer in listener.incoming().flatten() {
                scope.spawn(move || UnixStream::connect(DESKTOP).map(|desktop| self.show(viewer, &desktop)));
            }
        });
    }

    /// Until one of the two is gone, or `end_all`.
    fn show(&self, viewer: UnixStream, desktop: &UnixStream) {
        let viewer = Arc::new(viewer);
        {
            let mut open = self.lock();
            if open.ended_at.is_some_and(|at| at.elapsed() < CLOSED_FOR) {
                return;
            }
            open.viewers.push(viewer.clone());
        }
        std::thread::scope(|scope| {
            scope.spawn(|| pass_on(&viewer, desktop));
            pass_on(desktop, &viewer);
        });
        self.lock().viewers.retain(|open| !Arc::ptr_eq(open, &viewer));
    }

    /// For all computers, since nobody knows here which one is whose. The page of one that is still welcome comes back by itself
    /// (page/web-screen.ts), and is asked for its key again.
    pub fn end_all(&self) {
        let mut open = self.lock();
        open.ended_at = Some(Instant::now());
        for viewer in &open.viewers {
            let _ = viewer.shutdown(Shutdown::Both);
        }
    }

    fn lock(&self) -> MutexGuard<'_, Open> {
        self.open.lock().expect("no thread ends with the connections")
    }
}

/// The end of one direction is that of both.
fn pass_on(mut from: &UnixStream, mut to: &UnixStream) {
    let _ = io::copy(&mut from, &mut to);
    let _ = from.shutdown(Shutdown::Both);
    let _ = to.shutdown(Shutdown::Both);
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::computers::Computers;
    use std::io::{Read, Write};

    /// The far ends of a connection: the web server's and the desktop's.
    fn shown(desktop: &Arc<Desktop>) -> (UnixStream, UnixStream) {
        let (browser, viewer) = UnixStream::pair().unwrap();
        let (screen, far) = UnixStream::pair().unwrap();
        for end in [&browser, &far] {
            end.set_read_timeout(Some(Duration::from_secs(5))).unwrap();
        }
        let desktop = desktop.clone();
        std::thread::spawn(move || desktop.show(viewer, &screen));
        (browser, far)
    }

    fn passes(mut from: &UnixStream, mut to: &UnixStream) -> bool {
        let mut read = [0; 2];
        from.write_all(b"ab").is_ok() && to.read_exact(&mut read).is_ok() && read == *b"ab"
    }

    fn is_over(mut end: &UnixStream) -> bool {
        matches!(end.read(&mut [0]), Ok(0))
    }

    #[test]
    fn what_is_open_ends_for_all_and_nobody_slips_in_meanwhile() {
        let desktop = Arc::new(Desktop::default());
        let connections = [shown(&desktop), shown(&desktop)];
        for (browser, far) in &connections {
            assert!(passes(browser, far) && passes(far, browser));
        }
        desktop.end_all();
        for (browser, far) in &connections {
            assert!(is_over(browser) && is_over(far));
        }
        let (late, _far) = shown(&desktop);
        assert!(is_over(&late), "let in before the end, here only after it");

        std::thread::sleep(CLOSED_FOR);
        let (browser, far) = shown(&desktop);
        assert!(passes(&browser, &far), "one that is still welcome comes back");
        assert_eq!(desktop.lock().viewers.len(), 1, "nothing is kept of those that are over");
    }

    #[test]
    fn a_computer_that_is_removed_sees_no_more_of_it() {
        let data_dir = std::env::temp_dir().join(format!("lootnap-desktop-test-{}", std::process::id()));
        std::fs::create_dir_all(&data_dir).unwrap();
        let mut computers = Computers::open(&data_dir);
        let word = computers.invite()["word"].as_str().unwrap().to_string();
        let key = computers.add(&word, "PC").unwrap();
        let (browser, far) = shown(&computers.desktop);
        assert!(passes(&far, &browser));
        computers.remove(&computers.find(&key).unwrap()).unwrap();
        assert!(is_over(&browser));
        std::fs::remove_dir_all(data_dir).unwrap();
    }

    #[test]
    fn it_ends_with_either_side() {
        let desktop = Arc::new(Desktop::default());
        let (browser, far) = shown(&desktop);
        assert!(passes(&browser, &far));
        drop(browser);
        assert!(is_over(&far));
        let (browser, far) = shown(&desktop);
        assert!(passes(&browser, &far));
        drop(far);
        assert!(is_over(&browser));
    }
}
