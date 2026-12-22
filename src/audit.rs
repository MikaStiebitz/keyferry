use std::{
    fs::{File, OpenOptions},
    io::{Read, Seek, SeekFrom, Write},
    os::unix::fs::OpenOptionsExt,
    path::{Path, PathBuf},
    sync::Mutex,
};

use anyhow::{Result, anyhow};
use serde::Serialize;
use serde_json::Value;
use time::OffsetDateTime;

#[derive(Clone, Copy, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum Event {
    Requested,
    Stored,
    Added,
    Replaced,
    Copied,
    Cancelled,
    Expired,
    Started,
    Run,
    ApprovalGranted,
    ApprovalDenied,
    Removed,
    ApprovalRemoved,
    ApprovalsCleared,
}

const HISTORY_BYTES: u64 = 512 * 1024;

#[derive(Default)]
pub struct Context<'a> {
    pub names: &'a [&'a str],
    pub program: Option<&'a str>,
    pub argv_sha256: Option<&'a str>,
    pub exit_code: Option<i32>,
}

#[derive(Serialize)]
struct Record<'a> {
    #[serde(with = "time::serde::rfc3339")]
    time: OffsetDateTime,
    event: Event,
    secret_names: &'a [&'a str],
    program_path: Option<&'a str>,
    argv_sha256: Option<&'a str>,
    exit_code: Option<i32>,
}

pub struct Audit {
    file: Mutex<File>,
    path: PathBuf,
}

impl Audit {
    pub fn open(path: &Path) -> Result<Self> {
        use std::os::unix::fs::MetadataExt;
        let file = OpenOptions::new()
            .create(true)
            .append(true)
            .mode(0o600)
            .custom_flags(libc::O_NOFOLLOW | libc::O_NONBLOCK)
            .open(path)?;
        let metadata = file.metadata()?;
        anyhow::ensure!(
            metadata.is_file()
                && metadata.uid() == unsafe { libc::geteuid() }
                && metadata.mode() & 0o777 == 0o600,
            "Unsichere Audit-Datei"
        );
        Ok(Self {
            file: Mutex::new(file),
            path: path.to_owned(),
        })
    }

    pub fn record(&self, event: Event, context: Context<'_>) -> Result<()> {
        let record = Record {
            time: crate::vault::now(),
            event,
            secret_names: context.names,
            program_path: context.program,
            argv_sha256: context.argv_sha256,
            exit_code: context.exit_code,
        };
        let mut line = serde_json::to_vec(&record)
            .map_err(|_| anyhow!("Audit-Eintrag konnte nicht erstellt werden"))?;
        line.push(b'\n');
        self.file
            .lock()
            .unwrap()
            .write_all(&line)
            .map_err(|_| anyhow!("Audit-Eintrag konnte nicht geschrieben werden"))?;
        Ok(())
    }

    /// The newest entries first.
    pub fn history(&self, limit: usize) -> Result<Vec<Value>> {
        let mut file = File::open(&self.path)?;
        let start = file.metadata()?.len().saturating_sub(HISTORY_BYTES);
        file.seek(SeekFrom::Start(start))?;
        let mut bytes = Vec::new();
        file.read_to_end(&mut bytes)?;
        // A line cut off at the start does not parse and drops out.
        Ok(bytes
            .rsplit(|&byte| byte == b'\n')
            .filter_map(|line| serde_json::from_slice(line).ok())
            .take(limit)
            .collect())
    }

    /// For what has already happened: a full disk must not turn a success
    /// into an error, or the caller would do it again.
    pub fn log(&self, event: Event, context: Context<'_>) {
        if let Err(error) = self.record(event, context) {
            eprintln!("keyferry: {error}");
        }
    }

    pub fn log_named(&self, event: Event, name: &str) {
        self.log(
            event,
            Context {
                names: &[name],
                ..Context::default()
            },
        );
    }

    pub fn named(&self, event: Event, name: &str) -> Result<()> {
        self.record(
            event,
            Context {
                names: &[name],
                ..Context::default()
            },
        )
    }
}
