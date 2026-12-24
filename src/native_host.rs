//! Started by Chrome for each message of the extension. Values go in only.

use std::{
    collections::BTreeMap,
    fs,
    io::{self, Read, Write},
    path::{Path, PathBuf},
    time::Duration,
};

use anyhow::{Result, anyhow, ensure};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use zeroize::Zeroizing;

use crate::{client, secret::SecretValue, web};

const HOST: &str = "dev.keyferry.host";
/// Follows from the public key in extension/manifest.json.
pub const EXTENSION_ID: &str = "bdpokkcdldmddbdnjjikepnhbclcfinl";
pub const ORIGIN_SCHEME: &str = "chrome-extension://";
/// A value of 64 KiB, with room for JSON escapes.
const MESSAGE_LIMIT: usize = 256 * 1024;
/// Older files are not the download that the request is about.
const FRESH: Duration = Duration::from_secs(120);

#[derive(Deserialize)]
#[serde(tag = "type", rename_all = "snake_case")]
enum Message {
    Current {
        origin: String,
        #[serde(default)]
        visible: bool,
    },
    Report {
        request_id: String,
        origin: String,
        page: Value,
    },
    Capture {
        request_id: String,
        origin: String,
        value: SecretValue,
        #[serde(default)]
        also: BTreeMap<String, SecretValue>,
    },
    Issuer {
        request_id: String,
        origin: String,
        issuer: String,
    },
    Cancel {
        request_id: String,
    },
    Hello {
        version: Option<String>,
    },
    Claim,
    /// A finished download in the everyday Chrome.
    File {
        request_id: String,
        origin: String,
        path: PathBuf,
    },
}

#[derive(Serialize)]
struct Capture<'a> {
    r#type: &'static str,
    request_id: &'a str,
    origin: &'a str,
    value: &'a str,
    also: BTreeMap<&'a str, &'a str>,
    file: Option<&'a str>,
}

pub fn origin() -> String {
    format!("{ORIGIN_SCHEME}{EXTENSION_ID}/")
}

/// Where a Chrome with this data folder looks for the programs it may start.
pub fn manifest(chrome: &Path) -> PathBuf {
    chrome.join(format!("NativeMessagingHosts/{HOST}.json"))
}

pub fn allow(manifest: &Path, binary: &Path) -> Result<()> {
    let content = serde_json::to_vec_pretty(&json!({
        "name": HOST,
        "description": "Keyferry",
        "path": binary,
        "type": "stdio",
        "allowed_origins": [origin()],
    }))?;
    crate::setup::write(manifest, &content, 0o600)
}

pub fn serve(caller: &str) -> Result<()> {
    ensure!(caller == origin(), "Unknown extension");
    // An update takes the daemon away for a moment. A new key must not get lost then.
    client::stay_connected()?;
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
    ensure!(length <= MESSAGE_LIMIT, "The message is too large");
    let mut body = Zeroizing::new(vec![0; length]);
    input.read_exact(&mut body)?;
    // serde's own message could quote the input.
    serde_json::from_slice(&body).map_err(|_| anyhow!("Invalid message"))
}

fn forward(message: Message) -> Result<Value> {
    match message {
        Message::Current { origin, visible } => {
            let request = client::request(
                json!({"type": "CurrentCapture", "origin": origin, "visible": visible}),
            )?;
            Ok(json!({"ok": true, "request": request}))
        }
        Message::Report {
            request_id,
            origin,
            page,
        } => {
            client::request(json!({
                "type": "Report", "request_id": request_id, "origin": origin, "page": page,
            }))?;
            Ok(json!({"ok": true}))
        }
        Message::Cancel { request_id } => {
            client::request(json!({"type": "CancelRequest", "request_id": request_id}))?;
            Ok(json!({"ok": true}))
        }
        Message::Issuer {
            request_id,
            origin,
            issuer,
        } => {
            client::request(json!({
                "type": "CaptureIssuer", "request_id": request_id, "origin": origin, "issuer": issuer,
            }))?;
            Ok(json!({"ok": true}))
        }
        Message::Capture {
            request_id,
            origin,
            value,
            also,
        } => capture(&request_id, &origin, &value, &also, None),
        Message::Hello { version } => {
            let mut reply = client::request(json!({"type": "Hello", "version": version}))?;
            reply["ok"] = true.into();
            Ok(reply)
        }
        Message::Claim => {
            let mut reply = client::request(json!({"type": "Claim"}))?;
            reply["ok"] = true.into();
            Ok(reply)
        }
        Message::File {
            request_id,
            origin,
            path,
        } => {
            // Chrome may read the Downloads folder, and so may we as its child.
            // The daemon would have to ask the user first.
            let fresh = path
                .symlink_metadata()
                .and_then(|found| found.modified())
                .is_ok_and(|at| at.elapsed().is_ok_and(|age| age < FRESH));
            ensure!(path.is_absolute() && fresh, "Not a new download");
            let value = web::key_file(&path).ok_or_else(|| anyhow!("Not a key file"))?;
            let name = path.file_name().and_then(|name| name.to_str());
            let reply = capture(&request_id, &origin, &value, &BTreeMap::new(), name)?;
            fs::remove_file(&path)?;
            Ok(reply)
        }
    }
}

fn capture(
    request_id: &str,
    origin: &str,
    value: &SecretValue,
    also: &BTreeMap<String, SecretValue>,
    file: Option<&str>,
) -> Result<Value> {
    let mut payload = Zeroizing::new(Vec::with_capacity(1024));
    serde_json::to_writer(
        &mut *payload,
        &Capture {
            r#type: "Capture",
            request_id,
            origin,
            value: value.expose(),
            also: also
                .iter()
                .map(|(name, value)| (name.as_str(), value.expose()))
                .collect(),
            file,
        },
    )?;
    let mut reply = client::parse(&client::exchange(&payload)?)?;
    reply["ok"] = true.into();
    Ok(reply)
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
            assert_eq!(error, "Invalid message");
        }
        let huge = ((MESSAGE_LIMIT + 1) as u32).to_ne_bytes();
        assert!(read(&mut &huge[..]).is_err());
        assert!(serve("chrome-extension://aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa/").is_err());
    }
}
