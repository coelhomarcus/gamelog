//! One Uroboros at a time, so that two never write the catalogue together. The first one listens on
//! a port of this computer only; a later one asks it to show its window and quits.
//!
//! The port is written to a file beside the config. The first instance greets each caller, so
//! that a port taken by another program after a crash is never mistaken for Uroboros.

use std::{
    fs,
    io::{BufRead as _, BufReader, Write as _},
    net::{Ipv4Addr, SocketAddr, TcpListener, TcpStream},
    thread,
    time::Duration,
};

use tokio::sync::mpsc::{UnboundedReceiver, unbounded_channel};

use crate::config;

const FILE: &str = "instance.port";
const GREETING: &str = "uroboros";
/// What a later instance asks: to show the window.
const OPEN: &str = "open";
/// A Uroboros that does not answer this soon is taken for gone.
const TIMEOUT: Duration = Duration::from_millis(800);

/// Asks the Uroboros already running to show its window. False when there is none.
pub fn hand_over() -> bool {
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
    writeln!(&stream, "{OPEN}").is_ok()
}

/// Takes the requests of later instances. `None` when the port cannot be opened: each instance
/// then runs on its own, as before.
pub fn listen() -> Option<UnboundedReceiver<()>> {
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
            if line.trim() == OPEN && sender.send(()).is_err() {
                return;
            }
        }
    });
    Some(receiver)
}
