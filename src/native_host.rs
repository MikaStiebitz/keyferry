//! Started by Chrome for each message of the extension. Values go in only.

use std::io::{self, Read, Write};

use anyhow::{Result, anyhow, ensure};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use zeroize::Zeroizing;

use crate::{client, secret::SecretValue};

/// Follows from the public key in extension/manifest.json.
pub const EXTENSION_ID: &str = "bdpokkcdldmddbdnjjikepnhbclcfinl";
pub const ORIGIN_SCHEME: &str = "chrome-extension://";
const MESSAGE_LIMIT: usize = 64 * 1024;

#[derive(Deserialize)]
#[serde(tag = "type", rename_all = "snake_case")]
enum Message {
    Current,
    Capture {
        request_id: String,
        value: SecretValue,
    },
    Cancel {
        request_id: String,
    },
}

#[derive(Serialize)]
struct Capture<'a> {
    r#type: &'static str,
    request_id: &'a str,
    value: &'a str,
}

pub fn origin() -> String {
    format!("{ORIGIN_SCHEME}{EXTENSION_ID}/")
}

pub fn serve(caller: &str) -> Result<()> {
    ensure!(caller == origin(), "Unbekannte Erweiterung");
    let reply = match read(&mut io::stdin().lock()).and_then(forward) {
        Ok(reply) => reply,
        Err(error) => json!({"ok": false, "message": error.to_string()}),
    };
    let reply = serde_json::to_vec(&reply)?;
    let mut stdout = io::stdout().lock();
    stdout.write_all(&(reply.len() as u32).to_ne_bytes())?;
    stdout.write_all(&reply)?;
    Ok(stdout.flush()?)
}

fn read(input: &mut impl Read) -> Result<Message> {
    let mut header = [0; 4];
    input.read_exact(&mut header)?;
    let length = u32::from_ne_bytes(header) as usize;
    ensure!(length <= MESSAGE_LIMIT, "Nachricht ist zu groß");
    let mut body = Zeroizing::new(vec![0; length]);
    input.read_exact(&mut body)?;
    // serde's own message could quote the input.
    serde_json::from_slice(&body).map_err(|_| anyhow!("Ungültige Nachricht"))
}

fn forward(message: Message) -> Result<Value> {
    match message {
        Message::Current => {
            let request = client::request(json!({"type": "CurrentCapture"}))?;
            Ok(json!({"ok": true, "request": request}))
        }
        Message::Cancel { request_id } => {
            client::request(json!({"type": "CancelRequest", "request_id": request_id}))?;
            Ok(json!({"ok": true}))
        }
        Message::Capture { request_id, value } => {
            let mut payload = Zeroizing::new(Vec::with_capacity(1024));
            serde_json::to_writer(
                &mut *payload,
                &Capture {
                    r#type: "Capture",
                    request_id: &request_id,
                    value: value.expose(),
                },
            )?;
            client::parse(&client::exchange(&payload)?)?;
            Ok(json!({"ok": true}))
        }
    }
}

#[cfg(test)]
mod tests {
    use base64::{Engine, engine::general_purpose::STANDARD};
    use sha2::{Digest, Sha256};

    use super::*;

    fn frame(body: &[u8]) -> Vec<u8> {
        [&(body.len() as u32).to_ne_bytes()[..], body].concat()
    }

    #[test]
    fn extension_id_matches_the_manifest_key() {
        let manifest: Value =
            serde_json::from_str(include_str!("../extension/manifest.json")).unwrap();
        let key = STANDARD.decode(manifest["key"].as_str().unwrap()).unwrap();
        let id: String = hex::encode(&Sha256::digest(key)[..16])
            .chars()
            .map(|digit| char::from(b'a' + digit.to_digit(16).unwrap() as u8))
            .collect();
        assert_eq!(id, EXTENSION_ID);
    }

    #[test]
    fn bad_messages_are_refused_without_an_echo() {
        for body in [
            &b"not json hush"[..],
            br#"{"type":"list","value":"hush"}"#,
            br#"{"type":"capture","value":"hush"}"#,
        ] {
            let error = read(&mut &frame(body)[..]).err().unwrap().to_string();
            assert_eq!(error, "Ungültige Nachricht");
        }
        let huge = ((MESSAGE_LIMIT + 1) as u32).to_ne_bytes();
        assert!(read(&mut &huge[..]).is_err());
        assert!(serve("chrome-extension://aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa/").is_err());
    }
}
