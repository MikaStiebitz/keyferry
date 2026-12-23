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
                anyhow!("The Keyferry daemon is not running. For help: keyferry doctor")
            }
            _ => anyhow!("The Keyferry daemon cannot be reached ({error})"),
        })?;
    protocol::write_frame(&mut stream, payload)?;
    protocol::read_frame(&mut stream, REPLY_TIMEOUT)
        .map_err(|_| anyhow!("The Keyferry daemon refused or closed the connection"))
}

pub fn parse(reply: &[u8]) -> Result<Value> {
    let reply: Value =
        serde_json::from_slice(reply).map_err(|_| anyhow!("Invalid reply from the daemon"))?;
    if let Some(error) = reply.get("error").and_then(Value::as_str) {
        bail!("{error}");
    }
    Ok(reply)
}

/// For requests without a secret value; those go through `exchange`.
pub fn request(request: Value) -> Result<Value> {
    parse(&exchange(&serde_json::to_vec(&request)?)?)
}
