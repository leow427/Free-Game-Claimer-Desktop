//! Whether the server is alive: asked for its status over and over, on a thread of its own.

use std::net::UdpSocket;
use std::sync::mpsc::{self, Receiver, RecvTimeoutError, Sender};
use std::time::Duration;

use serde_json::json;

use super::{Client, Server, Status, Trouble};
use crate::schedule;

pub const INTERVAL: Duration = Duration::from_secs(30);

/// It ends with this.
pub struct Watch {
    answers: Receiver<Result<Status, Trouble>>,
    again: Sender<()>,
}

impl Watch {
    pub fn start(server: Server) -> Watch {
        let (answer, answers) = mpsc::channel();
        let (again, asked_again) = mpsc::channel();
        std::thread::spawn(move || {
            let client = Client::new(server);
            loop {
                let status = client.call(&json!({ "op": "status" })).and_then(|status| {
                    serde_json::from_value(status).map_err(|error| Trouble::Refused(format!("The server's answer makes no sense: {error}")))
                });
                // A server on the same network is there without the internet too, so it is asked first.
                let status = if status.is_err() && !(schedule::is_online() && has_way_out()) { Err(Trouble::Offline) } else { status };
                if answer.send(status).is_err() || asked_again.recv_timeout(INTERVAL) == Err(RecvTimeoutError::Disconnected) {
                    return;
                }
            }
        });
        Watch { answers, again }
    }

    /// Those that have come since the last look.
    pub fn answers(&self) -> Vec<Result<Status, Trouble>> {
        self.answers.try_iter().collect()
    }

    /// Now, since something is likely to have changed.
    pub fn ask_again(&self) {
        let _ = self.again.send(());
    }
}

/// `schedule::is_online` also counts networks that lead nowhere else, as a virtual one on Windows. This only has the system look for a way to addresses that are nobody's: nothing is sent.
fn has_way_out() -> bool {
    let ways = [("0.0.0.0:0", "192.0.2.1:9"), ("[::]:0", "[2001:db8::1]:9")];
    ways.iter().any(|(own, other)| UdpSocket::bind(own).and_then(|socket| socket.connect(other)).is_ok())
}

#[cfg(test)]
mod tests {
    #[test]
    fn a_computer_with_a_network_has_a_way_out() {
        // Whoever runs this without one learns nothing about the other case here.
        if crate::schedule::is_online() && !cfg!(target_os = "windows") || std::env::var_os("CI").is_some() {
            assert!(super::has_way_out());
        }
    }
}
