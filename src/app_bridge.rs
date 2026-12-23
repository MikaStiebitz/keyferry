//! Lets the Keyferry app use the daemon: one JSON object per line, both ways.
//! The app gets the same guarantee as an agent. No reply holds a value.

use std::{
    io::{self, BufRead, Write},
    thread,
};

use anyhow::{Result, anyhow, ensure};
use serde::{Deserialize, Serialize};
use serde_json::value::{RawValue, to_raw_value};
use zeroize::Zeroizing;

use crate::{client, detect, manager, secret::SecretValue};

const ALLOWED: &[&str] = &[
    "Status",
    "List",
    "ListApprovals",
    "History",
    "Add",
    "Replace",
    "Update",
    "SetExpiry",
    "Copy",
    "Remove",
    "ForgetApproval",
    "Browser",
    "SetBrowser",
    "SetFullAuto",
    "OpenRequest",
    "Answer",
    "CancelRequest",
];

#[derive(Deserialize)]
struct Line<'a> {
    id: u64,
    #[serde(borrow)]
    request: &'a RawValue,
}

#[derive(Deserialize)]
struct Kind {
    r#type: String,
}

#[derive(Deserialize)]
struct Detect {
    value: SecretValue,
}

#[derive(Serialize)]
struct Reply {
    id: u64,
    #[serde(skip_serializing_if = "Option::is_none")]
    reply: Option<Box<RawValue>>,
    #[serde(skip_serializing_if = "Option::is_none")]
    error: Option<String>,
}

pub fn serve() -> Result<()> {
    let mut input = io::stdin().lock();
    loop {
        let mut line = Zeroizing::new(Vec::with_capacity(4096));
        if input.read_until(b'\n', &mut line)? == 0 {
            return Ok(());
        }
        // A Touch ID prompt must not hold up the list behind it.
        thread::spawn(move || {
            let Ok(parsed) = serde_json::from_slice::<Line>(&line) else {
                return;
            };
            let (reply, error) = match answer(parsed.request) {
                Ok(reply) => (Some(reply), None),
                Err(error) => (None, Some(error.to_string())),
            };
            if let Ok(mut line) = serde_json::to_vec(&Reply {
                id: parsed.id,
                reply,
                error,
            }) {
                line.push(b'\n');
                let _ = io::stdout().lock().write_all(&line);
            }
        });
    }
}

fn answer(request: &RawValue) -> Result<Box<RawValue>> {
    let invalid = || anyhow!("Invalid request");
    let kind: Kind = serde_json::from_str(request.get()).map_err(|_| invalid())?;
    if kind.r#type == "Detect" {
        let Detect { value } = serde_json::from_str(request.get()).map_err(|_| invalid())?;
        let provider = if manager::is_reference(value.expose().trim()) {
            Some(manager::SOURCE)
        } else {
            detect::identify(value.expose())
        };
        return Ok(to_raw_value(&serde_json::json!({"provider": provider}))?);
    }
    ensure!(ALLOWED.contains(&kind.r#type.as_str()), "Invalid request");
    let reply = client::exchange(request.get().as_bytes())?;
    client::parse(&reply)?;
    RawValue::from_string(String::from_utf8(reply.to_vec())?).map_err(|_| anyhow!("Invalid reply"))
}
