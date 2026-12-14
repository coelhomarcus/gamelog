//! One Uroboros at a time. The first one listens on a port of this computer only; a later one,
//! opened by a shortcut on the desktop or by hand, hands it what it was asked and quits.
//!
//! The port is written to a file beside the config. The first instance greets each caller, so
//! that a port taken by another program after a crash is never mistaken for Uroboros.

use std::{
    env, fs,
    io::{BufRead as _, BufReader, Write as _},
    net::{Ipv4Addr, SocketAddr, TcpListener, TcpStream},
    thread,
    time::Duration,
};

use tokio::sync::mpsc::{UnboundedReceiver, unbounded_channel};

use crate::config;

const FILE: &str = "instance.port";
const GREETING: &str = "uroboros";
/// Passed by the shortcuts on the desktop: `--play <id of the game>`.
pub const PLAY: &str = "--play";
/// A Uroboros that does not answer this soon is taken for gone.
const TIMEOUT: Duration = Duration::from_millis(800);

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Request {
    /// Show the window.
    Open,
    /// Start a game of the catalogue.
    Play(i64),
}

impl Request {
    /// What the command line asks.
    pub fn from_args() -> Self {
        Self::parse(env::args().skip(1))
    }

    fn parse(mut args: impl Iterator<Item = String>) -> Self {
        while let Some(arg) = args.next() {
            if arg == PLAY
                && let Some(id) = args.next().and_then(|id| id.parse().ok())
            {
                return Self::Play(id);
            }
        }
        Self::Open
    }

    fn line(self) -> String {
        match self {
            Self::Open => "open".to_owned(),
            Self::Play(id) => format!("play {id}"),
        }
    }

    fn from_line(line: &str) -> Option<Self> {
        match line.trim().split_once(' ') {
            None if line.trim() == "open" => Some(Self::Open),
            Some(("play", id)) => id.parse().ok().map(Self::Play),
            _ => None,
        }
    }
}

/// Hands `request` to the Uroboros already running. False when there is none.
pub fn hand_over(request: Request) -> bool {
    let port = config::data_dir()
        .and_then(|dir| fs::read_to_string(dir.join(FILE)).ok())
        .and_then(|port| port.trim().parse::<u16>().ok());
    let Some(port) = port else {
        return false;
    };
    let address = SocketAddr::from((Ipv4Addr::LOCALHOST, port));
    let Ok(stream) = TcpStream::connect_timeout(&address, TIMEOUT) else {
        return false;
    };
    stream.set_read_timeout(Some(TIMEOUT)).ok();
    let mut greeting = String::new();
    if BufReader::new(&stream).read_line(&mut greeting).is_err() || greeting.trim() != GREETING {
        return false;
    }
    writeln!(&stream, "{}", request.line()).is_ok()
}

/// Takes the requests of later instances. `None` when the port cannot be opened: each instance
/// then runs on its own, as before.
pub fn listen() -> Option<UnboundedReceiver<Request>> {
    let listener = TcpListener::bind((Ipv4Addr::LOCALHOST, 0)).ok()?;
    let port = listener.local_addr().ok()?.port();
    let dir = config::data_dir()?;
    fs::create_dir_all(&dir).ok()?;
    fs::write(dir.join(FILE), port.to_string()).ok()?;
    let (sender, receiver) = unbounded_channel();
    thread::spawn(move || {
        for stream in listener.incoming().flatten() {
            stream.set_read_timeout(Some(TIMEOUT)).ok();
            if writeln!(&stream, "{GREETING}").is_err() {
                continue;
            }
            let mut line = String::new();
            if BufReader::new(&stream).read_line(&mut line).is_err() {
                continue;
            }
            if let Some(request) = Request::from_line(&line)
                && sender.send(request).is_err()
            {
                return;
            }
        }
    });
    Some(receiver)
}

#[cfg(test)]
mod tests {
    use super::Request;

    fn parse(args: &[&str]) -> Request {
        Request::parse(args.iter().map(|arg| (*arg).to_owned()))
    }

    #[test]
    fn reads_what_the_command_line_asks() {
        assert_eq!(parse(&[]), Request::Open);
        assert_eq!(parse(&["--play", "42"]), Request::Play(42));
        assert_eq!(parse(&["--play", "x"]), Request::Open);
        assert_eq!(parse(&["--play"]), Request::Open);
    }

    #[test]
    fn a_request_survives_the_line() {
        for request in [Request::Open, Request::Play(42)] {
            assert_eq!(
                Request::from_line(&format!("{}\n", request.line())),
                Some(request)
            );
        }
        assert_eq!(Request::from_line("delete everything"), None);
    }
}
