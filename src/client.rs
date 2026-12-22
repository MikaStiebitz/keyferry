//! The daemon's side of every other mode: one request, one reply.

use std::{io, os::unix::net::UnixStream, time::Duration};

use anyhow::{Result, anyhow, bail};
use serde_json::Value;
use zeroize::Zeroizing;

use crate::{paths::Paths, protocol};

// Longest approval prompt plus longest command, with some room for a queue.
const REPLY_TIMEOUT: Duration = Duration::from_secs(870);

pub fn exchange(payload: &[u8]) -> Result<Zeroizing<Vec<u8>>> {
    let mut stream =
        UnixStream::connect(Paths::discover()?.socket).map_err(|error| match error.kind() {
            io::ErrorKind::NotFound | io::ErrorKind::ConnectionRefused => {
                anyhow!("Der Keyferry-Daemon läuft nicht. Hilfe: keyferry doctor")
            }
            _ => anyhow!("Der Keyferry-Daemon ist nicht erreichbar ({error})"),
        })?;
    protocol::write_frame(&mut stream, payload)?;
    protocol::read_frame(&mut stream, REPLY_TIMEOUT)
        .map_err(|_| anyhow!("Der Keyferry-Daemon hat die Verbindung abgelehnt oder beendet"))
}

pub fn parse(reply: &[u8]) -> Result<Value> {
    let reply: Value =
        serde_json::from_slice(reply).map_err(|_| anyhow!("Ungültige Antwort des Daemons"))?;
    if let Some(error) = reply.get("error").and_then(Value::as_str) {
        bail!("{error}");
    }
    Ok(reply)
}

/// For requests without a secret value; those go through `exchange`.
pub fn request(request: Value) -> Result<Value> {
    parse(&exchange(&serde_json::to_vec(&request)?)?)
}
