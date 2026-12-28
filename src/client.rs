//! The daemon's side of every other mode: one request, one reply.

use std::{
    fs,
    io::{self, BufRead, Read, Write},
    os::unix::{fs::MetadataExt, net::UnixStream},
    path::{Path, PathBuf},
    process::{Command, Stdio},
    sync::OnceLock,
    thread,
    time::{Duration, Instant},
};

use anyhow::{Context, Result, anyhow, bail, ensure};
use serde::Deserialize;
use serde_json::Value;
use zeroize::Zeroizing;

use crate::{paths::Paths, protocol};

// Longest approval prompt plus longest command, with some room for a queue.
const REPLY_TIMEOUT: Duration = Duration::from_secs(870);
/// An update or a crash takes the daemon away for a few seconds.
const RETURN_TIMEOUT: Duration =
    Duration::from_secs(if cfg!(feature = "testing") { 5 } else { 20 });
/// What an agent may ask for, and so what may go through `relay`.
const RELAYED: &[&str] = &[
    "List",
    "RequestGithubToken",
    "RequestSecret",
    "WaitRequest",
    "SetExpiry",
    "Run",
    "RunAndStore",
    "Add",
    "WriteEnv",
];

/// The program file this process was started from.
struct Origin {
    path: PathBuf,
    file: (u64, u64),
}

static ORIGIN: OnceLock<Origin> = OnceLock::new();

fn identity(path: &Path) -> io::Result<(u64, u64)> {
    fs::metadata(path).map(|found| (found.dev(), found.ino()))
}

/// For processes that live as long as an agent session, across updates.
pub fn stay_connected() -> Result<()> {
    let path = std::env::current_exe()?;
    let file = identity(&path)?;
    let _ = ORIGIN.set(Origin { path, file });
    Ok(())
}

fn connect() -> Result<UnixStream> {
    let socket = Paths::discover()?.socket;
    let deadline = Instant::now() + RETURN_TIMEOUT;
    let mut started = false;
    loop {
        let error = match UnixStream::connect(&socket) {
            Ok(stream) => return Ok(stream),
            Err(error) => error,
        };
        let away = matches!(
            error.kind(),
            io::ErrorKind::NotFound | io::ErrorKind::ConnectionRefused
        );
        ensure!(away, "The Keyferry daemon cannot be reached ({error})");
        ensure!(
            ORIGIN.get().is_some() && Instant::now() < deadline,
            "The Keyferry daemon is not running. For help: keyferry doctor"
        );
        if !started {
            started = true;
            crate::setup::start_daemon();
        }
        thread::sleep(Duration::from_millis(200));
    }
}

pub fn exchange(payload: &[u8]) -> Result<Zeroizing<Vec<u8>>> {
    // After an update the daemon no longer accepts this process: its code is not
    // the code on the disk any more. The new program speaks for it.
    if let Some(origin) = ORIGIN.get()
        && identity(&origin.path).ok() != Some(origin.file)
    {
        return through(&origin.path, payload);
    }
    let mut stream = connect()?;
    protocol::write_frame(&mut stream, payload)?;
    protocol::read_frame(&mut stream, REPLY_TIMEOUT)
        .map_err(|_| anyhow!("The Keyferry daemon refused or closed the connection"))
}

fn through(program: &Path, payload: &[u8]) -> Result<Zeroizing<Vec<u8>>> {
    let gone = "Keyferry was updated or removed. Start a new agent session";
    let mut child = Command::new(program)
        .arg("relay")
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .spawn()
        .context(gone)?;
    // Stays open until the reply is here: its end tells the other side to stop.
    let mut input = child.stdin.take().context(gone)?;
    let mut output = child.stdout.take().context(gone)?;
    let mut reply = Zeroizing::new(Vec::with_capacity(protocol::MAX_FRAME));
    let done = input
        .write_all(payload)
        .and_then(|()| input.write_all(b"\n"))
        .and_then(|()| output.read_to_end(&mut reply));
    drop(input);
    let _ = child.wait();
    done.context(gone)?;
    ensure!(!reply.is_empty(), "{gone}");
    Ok(reply)
}

/// One request of an agent session that is older than this program.
pub fn relay() -> Result<()> {
    #[derive(Deserialize)]
    struct Kind {
        r#type: String,
    }
    stay_connected()?;
    let mut line = Zeroizing::new(Vec::with_capacity(protocol::MAX_FRAME + 1));
    io::stdin()
        .lock()
        .take(protocol::MAX_FRAME as u64 + 1)
        .read_until(b'\n', &mut line)?;
    let kind: Kind = serde_json::from_slice(&line).map_err(|_| anyhow!("Invalid request"))?;
    ensure!(RELAYED.contains(&kind.r#type.as_str()), "Invalid request");
    thread::spawn(|| {
        // The session has ended. The daemon starts nothing for a caller that is gone.
        let _ = io::copy(&mut io::stdin().lock(), &mut io::sink());
        std::process::exit(1);
    });
    let reply = exchange(line.trim_ascii_end()).unwrap_or_else(|error| {
        let error = serde_json::json!({"error": error.to_string()});
        Zeroizing::new(error.to_string().into_bytes())
    });
    let mut stdout = io::stdout().lock();
    stdout.write_all(&reply)?;
    Ok(stdout.flush()?)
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
    // Only asks, so it can be sent again when the daemon restarts in between.
    let harmless = matches!(request["type"].as_str(), Some("List" | "WaitRequest"));
    let payload = serde_json::to_vec(&request)?;
    let mut reply = exchange(&payload);
    for _ in 0..2 {
        if reply.is_ok() || !harmless || ORIGIN.get().is_none() {
            break;
        }
        thread::sleep(Duration::from_millis(500));
        reply = exchange(&payload);
    }
    parse(&reply?)
}

#[derive(serde::Serialize)]
pub struct Add<'a> {
    pub name: &'a str,
    pub value: &'a str,
    pub project: Option<&'a str>,
    pub environment: Option<&'a str>,
    pub expires_on: Option<&'a str>,
    pub note: &'a str,
    /// Name of the file that the value comes from.
    pub file: Option<&'a str>,
    /// If a request with this name is open, this is the key it waits for.
    pub finish: bool,
}

pub fn add(secret: &Add) -> Result<()> {
    #[derive(serde::Serialize)]
    struct Request<'a> {
        r#type: &'static str,
        #[serde(flatten)]
        secret: &'a Add<'a>,
    }
    let mut payload = Zeroizing::new(Vec::with_capacity(secret.value.len() * 2 + 2048));
    serde_json::to_writer(
        &mut *payload,
        &Request {
            r#type: "Add",
            secret,
        },
    )?;
    parse(&exchange(&payload)?).map(drop)
}
