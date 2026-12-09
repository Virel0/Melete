//! Whether Melete answers. `melete healthcheck` is the image's healthcheck, so `docker ps` shows
//! a Melete that stopped answering as unhealthy; and a watchdog thread inside the server ends
//! the process when it stops answering, so the container's restart policy starts it again
//! (Docker on its own restarts a container only when its process exits). Both ask
//! `GET /api/v1/health` on the server's own port from inside the container, which every way in
//! allows, and read only the status line.

use std::io::{Read, Write};
use std::net::{IpAddr, Ipv4Addr, Ipv6Addr, SocketAddr, TcpStream};
use std::time::Duration;

/// How often the watchdog asks.
pub const EVERY: Duration = Duration::from_secs(30);

/// How long one ask may take.
pub const TIMEOUT: Duration = Duration::from_secs(10);

/// Unanswered asks in a row after which the watchdog ends the process: two minutes.
pub const TRIES: u32 = 4;

/// Where to ask a server listening at `bind`: itself, on the loopback address when it listens
/// on every address.
pub fn local(bind: SocketAddr) -> SocketAddr {
    let ip = match bind.ip() {
        IpAddr::V4(ip) if ip.is_unspecified() => IpAddr::V4(Ipv4Addr::LOCALHOST),
        IpAddr::V6(ip) if ip.is_unspecified() => IpAddr::V6(Ipv6Addr::LOCALHOST),
        ip => ip,
    };
    SocketAddr::new(ip, bind.port())
}

/// Whether the server at `addr` answers `GET /api/v1/health` with a 2xx within `timeout`.
pub fn answers(addr: SocketAddr, timeout: Duration) -> bool {
    let ask = || -> std::io::Result<bool> {
        let mut stream = TcpStream::connect_timeout(&addr, timeout)?;
        stream.set_read_timeout(Some(timeout))?;
        stream.set_write_timeout(Some(timeout))?;
        stream.write_all(
            b"GET /api/v1/health HTTP/1.1\r\nHost: localhost\r\nConnection: close\r\n\r\n",
        )?;
        // "HTTP/1.1 200": the status is the second word of the first line.
        let mut start = [0_u8; 12];
        stream.read_exact(&mut start)?;
        Ok(start.starts_with(b"HTTP/1.") && start.get(9) == Some(&b'2'))
    };
    ask().unwrap_or(false)
}

/// `melete healthcheck`: 0 when the server set up by the environment (`MELETE_BIND`) answers,
/// else 1. Says which, and nothing else.
pub fn command() -> i32 {
    let bind = std::env::var("MELETE_BIND")
        .ok()
        .and_then(|value| value.parse().ok())
        .unwrap_or(crate::config::DEFAULT_BIND);
    if answers(local(bind), TIMEOUT) {
        println!("Melete answers");
        0
    } else {
        println!("Melete didn't answer within {} seconds", TIMEOUT.as_secs());
        1
    }
}

/// Counts the watchdog's unanswered asks in a row.
#[derive(Debug, Default)]
pub struct Watchdog {
    unanswered: u32,
}

impl Watchdog {
    /// Notes one ask; whether it's time to give up.
    pub fn asked(&mut self, answered: bool) -> bool {
        self.unanswered = if answered { 0 } else { self.unanswered + 1 };
        self.unanswered >= TRIES
    }
}

/// Starts the watchdog on a thread of its own, outside the async runtime it watches: every
/// [`EVERY`] it asks the server at `bind`, and after [`TRIES`] unanswered asks in a row it logs
/// why and ends the process.
pub fn watch(bind: SocketAddr) {
    let addr = local(bind);
    let started = std::thread::Builder::new()
        .name("watchdog".into())
        .spawn(move || {
            let mut watchdog = Watchdog::default();
            loop {
                std::thread::sleep(EVERY);
                let answered = answers(addr, TIMEOUT);
                if !answered {
                    tracing::warn!("Melete didn't answer its own health check");
                }
                if watchdog.asked(answered) {
                    tracing::error!(
                        "Melete hasn't answered its own health check for two minutes; ending so it's restarted"
                    );
                    std::process::exit(1);
                }
            }
        });
    if let Err(err) = started {
        tracing::warn!(error = %err, "couldn't start the watchdog");
    }
}

#[cfg(test)]
mod tests;
