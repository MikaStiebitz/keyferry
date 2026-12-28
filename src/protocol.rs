use std::{
    collections::{BTreeMap, BTreeSet},
    io::{self, Read, Write},
    os::{fd::AsRawFd, unix::net::UnixStream},
    path::Path,
    time::{Duration, Instant},
};

use anyhow::{Result, anyhow, ensure};
use serde::{Deserialize, Serialize};
use serde_json::Value;
use time::OffsetDateTime;
use zeroize::Zeroizing;

use crate::{
    browser::Browser,
    github::TokenRequest,
    output::StoreOutput,
    page::PageReport,
    process,
    secret::SecretValue,
    vault::{Approval, Environment, Permissions, SecretMetadata},
    web::WebRequest,
};

pub const MAX_FRAME: usize = 1024 * 1024;
pub const FRAME_TIMEOUT: Duration = Duration::from_secs(5);

#[derive(Debug, Deserialize)]
pub struct RunRequest {
    pub argv: Vec<String>,
    pub cwd: String,
    pub env: BTreeMap<String, String>,
    /// Variables that get the path of a file with the value, not the value.
    #[serde(default)]
    pub as_files: BTreeSet<String>,
    #[serde(default = "default_run_timeout")]
    pub timeout_secs: u64,
    /// The command creates a key: its output goes into the vault, not to the agent.
    pub store: Option<StoreOutput>,
}

fn default_run_timeout() -> u64 {
    120
}

fn default_wait_timeout() -> u64 {
    50
}

#[derive(Debug, Deserialize)]
pub struct AddRequest {
    pub name: String,
    pub value: SecretValue,
    /// Calendar day, for example 2027-03-31.
    pub expires_on: Option<String>,
    #[serde(default)]
    pub note: String,
    pub project: Option<String>,
    pub environment: Option<Environment>,
    /// Name of the file that the value comes from.
    pub file: Option<String>,
    /// If a request with this name is open, this is the key it waits for.
    #[serde(default)]
    pub finish: bool,
}

#[derive(Debug, Deserialize)]
#[serde(tag = "type")]
#[allow(clippy::enum_variant_names)]
pub enum Request {
    Status,
    List,
    RequestGithubToken {
        #[serde(flatten)]
        token: TokenRequest,
    },
    RequestSecret {
        #[serde(flatten)]
        web: WebRequest,
    },
    WaitRequest {
        request_id: String,
        #[serde(default = "default_wait_timeout")]
        timeout_secs: u64,
    },
    CurrentCapture {
        /// Where the page comes from. Chrome vouches for it, the page cannot choose it.
        origin: String,
        /// The user has the page in front of them.
        #[serde(default)]
        visible: bool,
    },
    /// How far the page is, for the agent.
    Report {
        request_id: String,
        origin: String,
        page: PageReport,
    },
    Capture {
        request_id: String,
        origin: String,
        value: SecretValue,
        /// Further values that the request named, under the name for the secret.
        #[serde(default)]
        also: BTreeMap<String, SecretValue>,
        /// Name of the downloaded file that the value comes from.
        file: Option<String>,
    },
    /// The extension introduces itself. Before 0.2 it did not say its version.
    Hello {
        version: Option<String>,
    },
    /// The user's Chrome asks for the page to open.
    Claim,
    /// Where requests open.
    Browser,
    SetBrowser {
        browser: Browser,
    },
    /// Create and save keys without asking the user.
    SetFullAuto {
        on: bool,
    },
    /// What the user has to do right now, for the app.
    OpenRequest,
    /// The user hands over the key in the app.
    Answer {
        request_id: String,
        value: SecretValue,
        /// Name of the file that the value comes from.
        file: Option<String>,
    },
    /// Apple's issuer ID. Commands need it next to the key, and it is no secret.
    CaptureIssuer {
        request_id: String,
        origin: String,
        issuer: String,
    },
    CancelRequest {
        request_id: String,
    },
    Run {
        #[serde(flatten)]
        run: RunRequest,
    },
    /// A kind of its own: an older daemon must refuse it, not return the output.
    /// Puts secrets into a `.env` file. The values go to the file, not to the caller.
    WriteEnv {
        path: String,
        /// Variable mapped to the name of a secret.
        env: BTreeMap<String, String>,
    },
    RunAndStore {
        #[serde(flatten)]
        run: RunRequest,
    },
    Add {
        #[serde(flatten)]
        add: AddRequest,
    },
    /// Changes what is written on a secret, never the secret itself.
    Update {
        name: String,
        note: String,
        project: Option<String>,
        environment: Option<Environment>,
    },
    Replace {
        name: String,
        value: SecretValue,
        /// Calendar day, for example 2027-03-31.
        expires_on: Option<String>,
    },
    /// Without a date the secret never expires.
    SetExpiry {
        name: String,
        expires_on: Option<String>,
    },
    Copy {
        name: String,
    },
    Remove {
        name: String,
    },
    ListApprovals,
    ForgetApproval {
        key: String,
    },
    ClearApprovals,
    History {
        limit: usize,
    },
    #[cfg(feature = "testing")]
    TestSeed {
        name: String,
        value: SecretValue,
    },
}

#[derive(Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum CaptureStatus {
    Pending,
    Stored,
    Expired,
    Cancelled,
}

impl CaptureStatus {
    pub fn message(self) -> &'static str {
        match self {
            Self::Pending => {
                "The request is open. If the user cannot find the page, send the same request again: that opens it again"
            }
            Self::Stored => "Stored. Use the names in `stored`",
            Self::Expired => "The request has expired",
            Self::Cancelled => "The request was cancelled",
        }
    }
}

#[derive(Serialize)]
#[serde(untagged)]
pub enum CaptureInfo<'a> {
    Github {
        request_id: &'a str,
        name: &'a str,
        permissions: &'a Permissions,
        expires_in_days: u16,
    },
    Web {
        request_id: &'a str,
        name: &'a str,
        host: &'a str,
        fill: &'a BTreeMap<String, String>,
        /// Regular expression for keys that can be recognized on a page.
        pattern: &'a str,
        auto: bool,
        /// Buttons on the way to the form, for full auto.
        press: &'a [String],
        /// Where a page goes back to when it was led astray.
        url: &'a str,
        prepared: bool,
        take: Option<&'a str>,
        also: &'a BTreeMap<String, String>,
        /// Goes up when the agent changes its request.
        revision: u32,
    },
}

/// A request as the user sees it in the app.
#[derive(Serialize)]
pub struct RequestInfo<'a> {
    pub request_id: &'a str,
    pub name: &'a str,
    pub url: &'a str,
    /// Set if nobody fills in the form for the user.
    pub enter_by_hand: Option<&'a BTreeMap<String, String>>,
    /// The user copies the key, usually in their default browser.
    pub in_default_browser: bool,
    /// The same, but in Chrome, because the user has chosen it.
    pub in_chrome: bool,
    #[serde(with = "time::serde::rfc3339")]
    pub expires_at: OffsetDateTime,
}

#[derive(Serialize)]
pub struct RunOutput {
    pub stdout: String,
    pub stderr: String,
    pub exit_code: Option<i32>,
    pub timed_out: bool,
    pub truncated: bool,
    #[serde(flatten)]
    pub kept: Option<KeptOutput>,
}

/// What became of an output that the agent does not get to see.
#[derive(Serialize)]
pub struct KeptOutput {
    /// Names of the new secrets.
    pub stored: Vec<String>,
    pub next_step: &'static str,
    /// Names of the fields in the output, if the value was not where it should be.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub fields: Vec<String>,
}

#[derive(Serialize)]
#[serde(untagged)]
pub enum Response<'a> {
    Error {
        error: &'a str,
    },
    Ok {
        ok: bool,
    },
    Status {
        status: &'static str,
        version: &'static str,
    },
    List {
        secrets: Vec<&'a SecretMetadata>,
    },
    Approvals {
        approvals: &'a [Approval],
    },
    Copied {
        clears_in_secs: u64,
    },
    Written {
        file: &'a str,
        /// Variable mapped to the name of the secret.
        written: &'a BTreeMap<String, String>,
        /// Variables that had another line before.
        replaced: Vec<&'a str>,
        claude_code_blocked: bool,
        next_step: &'static str,
    },
    History {
        history: Vec<Value>,
    },
    Pending {
        request_id: &'a str,
        status: CaptureStatus,
        #[serde(with = "time::serde::rfc3339")]
        expires_at: OffsetDateTime,
        #[serde(skip_serializing_if = "Option::is_none")]
        enter_by_hand: Option<&'a BTreeMap<String, String>>,
        /// For the agent, because it depends on the browser.
        next_step: &'static str,
    },
    CaptureStatus {
        status: CaptureStatus,
        message: &'static str,
        /// Names of the new secrets.
        #[serde(skip_serializing_if = "<[String]>::is_empty")]
        stored: &'a [String],
        /// What the request also asked for and did not get.
        #[serde(skip_serializing_if = "<[String]>::is_empty")]
        missing: &'a [String],
    },
    Captured {
        stored: &'a [String],
        /// Labels of the values that the request still waits for.
        next: Vec<&'a str>,
    },
    /// Still open, with what the page looks like.
    Waiting {
        status: CaptureStatus,
        next_step: &'static str,
        /// Written by a website.
        page_note: &'static str,
        page: &'a PageReport,
        #[serde(skip_serializing_if = "Option::is_none")]
        rest_note: Option<&'static str>,
        /// As in `CaptureStatus`.
        #[serde(skip_serializing_if = "<[String]>::is_empty")]
        stored: &'a [String],
        #[serde(skip_serializing_if = "<[String]>::is_empty")]
        missing: &'a [String],
    },
    Hello {
        everyday: bool,
        /// A request waits for the user's Chrome.
        waiting: bool,
        version: &'static str,
    },
    Claimed {
        request_id: &'a str,
        url: &'a str,
        /// The form is filled in already, in a tab that is open.
        prepared: bool,
    },
    Browser {
        browser: Browser,
        /// The extension in the user's Chrome has answered.
        connected: bool,
        full_auto: bool,
        /// The folder of the extension, for adding it by hand.
        extension: &'a Path,
        /// Opening it in Chrome makes the extension say hello.
        page: String,
    },
    CurrentCapture(Option<CaptureInfo<'a>>),
    OpenRequest {
        request: Option<RequestInfo<'a>>,
    },
}

pub fn read_request(stream: &mut UnixStream) -> Result<Request> {
    let frame = read_frame(stream, FRAME_TIMEOUT)?;
    serde_json::from_slice(&frame).map_err(|_| anyhow!("Invalid request"))
}

/// Socket timeouts are no option here: macOS refuses to set them once the
/// other side has closed, even if its reply is still waiting to be read.
fn wait(stream: &UnixStream, event: libc::c_short, deadline: Instant) -> io::Result<()> {
    let left = deadline.saturating_duration_since(Instant::now());
    if left.is_zero() {
        return Err(io::ErrorKind::TimedOut.into());
    }
    let millis = left.as_millis().clamp(1, i32::MAX as u128) as i32;
    process::poll(stream.as_raw_fd(), event, millis)
}

pub fn read_frame(stream: &mut UnixStream, timeout: Duration) -> Result<Zeroizing<Vec<u8>>> {
    let deadline = Instant::now() + timeout;
    stream.set_nonblocking(true)?;
    let mut read = |mut buffer: &mut [u8]| -> io::Result<()> {
        while !buffer.is_empty() {
            match stream.read(buffer) {
                Ok(0) => return Err(io::ErrorKind::UnexpectedEof.into()),
                Ok(size) => buffer = &mut buffer[size..],
                Err(error) if error.kind() == io::ErrorKind::WouldBlock => {
                    wait(stream, libc::POLLIN, deadline)?;
                }
                Err(error) if error.kind() == io::ErrorKind::Interrupted => (),
                Err(error) => return Err(error),
            }
        }
        Ok(())
    };
    let mut header = [0; 4];
    read(&mut header)?;
    let length = u32::from_be_bytes(header) as usize;
    ensure!(length <= MAX_FRAME, "The message exceeds 1 MiB");
    let mut payload = Zeroizing::new(vec![0; length]);
    read(&mut payload)?;
    Ok(payload)
}

pub fn write_frame(stream: &mut UnixStream, payload: &[u8]) -> Result<()> {
    ensure!(payload.len() <= MAX_FRAME, "The message exceeds 1 MiB");
    let deadline = Instant::now() + FRAME_TIMEOUT;
    stream.set_nonblocking(true)?;
    for mut bytes in [&(payload.len() as u32).to_be_bytes()[..], payload] {
        while !bytes.is_empty() {
            match stream.write(bytes) {
                Ok(0) => return Err(io::Error::from(io::ErrorKind::WriteZero).into()),
                Ok(size) => bytes = &bytes[size..],
                Err(error) if error.kind() == io::ErrorKind::WouldBlock => {
                    wait(stream, libc::POLLOUT, deadline)?;
                }
                Err(error) if error.kind() == io::ErrorKind::Interrupted => (),
                Err(error) => return Err(error.into()),
            }
        }
    }
    Ok(())
}

pub fn encode_response(response: &Response<'_>) -> Vec<u8> {
    match serde_json::to_vec(response) {
        Ok(bytes) if bytes.len() <= MAX_FRAME => bytes,
        _ => r#"{"error":"Could not transfer the reply"}"#.as_bytes().to_vec(),
    }
}

pub fn encode_run_output(mut output: RunOutput) -> Vec<u8> {
    let fits = |output: &RunOutput| {
        serde_json::to_vec(output)
            .ok()
            .filter(|bytes| bytes.len() <= MAX_FRAME)
    };
    if let Some(bytes) = fits(&output) {
        return bytes;
    }
    // A JSON control-character escape can take six bytes for a single output byte.
    let budget = (MAX_FRAME - 1024) / 2;
    for stream in [&mut output.stdout, &mut output.stderr] {
        let mut remaining = budget;
        for (index, character) in stream.char_indices() {
            let encoded = match character {
                '"' | '\\' | '\u{8}' | '\t' | '\n' | '\u{c}' | '\r' => 2,
                '\u{0}'..='\u{1f}' => 6,
                character => character.len_utf8(),
            };
            if remaining < encoded {
                stream.truncate(index);
                break;
            }
            remaining -= encoded;
        }
    }
    output.truncated = true;
    fits(&output).unwrap_or_else(|| {
        encode_response(&Response::Error {
            error: "Could not transfer the command output",
        })
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn capture_debug_has_no_value() {
        let request: Request =
            serde_json::from_str(r#"{"type":"Capture","request_id":"id","origin":"https://github.com","value":"erase-me"}"#)
                .unwrap();
        let debug = format!("{request:?}");
        assert!(debug.contains("<redacted>"));
        assert!(!debug.contains("erase-me"));
    }
    #[test]
    fn reply_is_readable_after_the_sender_closed() {
        let (mut server, mut client) = UnixStream::pair().unwrap();
        write_frame(&mut server, b"reply").unwrap();
        drop(server);
        assert_eq!(*read_frame(&mut client, FRAME_TIMEOUT).unwrap(), b"reply");
        assert!(read_frame(&mut client, FRAME_TIMEOUT).is_err());
    }

    #[test]
    fn silent_peer_times_out() {
        let (_silent, mut client) = UnixStream::pair().unwrap();
        let begin = Instant::now();
        assert!(read_frame(&mut client, Duration::from_millis(50)).is_err());
        assert!(begin.elapsed() < Duration::from_secs(2));
    }

    #[test]
    fn run_output_fits_even_with_json_escapes() {
        let frame = encode_run_output(RunOutput {
            stdout: "\0".repeat(100 * 1024),
            stderr: "\0".repeat(100 * 1024),
            exit_code: Some(0),
            timed_out: false,
            truncated: false,
            kept: None,
        });
        let value: serde_json::Value = serde_json::from_slice(&frame).unwrap();
        assert_eq!(value["exit_code"], 0);
        assert_eq!(value["truncated"], true);
        assert!(frame.len() <= MAX_FRAME);
    }
}
