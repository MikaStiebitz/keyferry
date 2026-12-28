use std::{
    fs::{self, File, OpenOptions},
    io::{Read, Seek, SeekFrom, Write},
    os::unix::fs::OpenOptionsExt,
    path::{Path, PathBuf},
    sync::Mutex,
};

use anyhow::{Result, anyhow};
use chacha20poly1305::{
    Tag, XChaCha20Poly1305, XNonce,
    aead::{AeadInOut, KeyInit},
};
use serde::Serialize;
use serde_json::Value;
use time::OffsetDateTime;

use crate::keychain::{MasterKey, random};

#[derive(Clone, Copy, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum Event {
    Requested,
    Stored,
    Added,
    Replaced,
    Updated,
    Copied,
    /// Secrets went into a `.env` file.
    Written,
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

const HISTORY_BYTES: u64 = 1024 * 1024;
const CONTEXT: &[u8] = b"KFA1";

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

/// One encrypted entry per line: names and programs are nobody else's business.
pub struct Audit {
    file: Mutex<File>,
    path: PathBuf,
    key: MasterKey,
}

impl Audit {
    pub fn open(path: &Path, key: MasterKey) -> Result<Self> {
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
            "The audit file is not safe"
        );
        let audit = Self {
            file: Mutex::new(file),
            path: path.to_owned(),
            key,
        };
        // Earlier versions wrote the log in the clear.
        let old = path.with_extension("jsonl");
        if let Ok(text) = fs::read_to_string(&old) {
            for line in text.lines() {
                audit.write(line.as_bytes())?;
            }
            audit.file.lock().unwrap().sync_all()?;
            fs::remove_file(old)?;
        }
        Ok(audit)
    }

    fn write(&self, record: &[u8]) -> Result<()> {
        let nonce: XNonce = (*random::<24>()?).into();
        let mut sealed = record.to_vec();
        let tag = XChaCha20Poly1305::new(self.key.as_ref().try_into()?)
            .encrypt_inout_detached(&nonce, CONTEXT, sealed.as_mut_slice().into())
            .map_err(|_| anyhow!("Could not encrypt the audit entry"))?;
        let line = [nonce.as_slice(), &sealed, tag.as_slice()].concat();
        self.file
            .lock()
            .unwrap()
            .write_all(format!("{}\n", hex::encode(line)).as_bytes())
            .map_err(|_| anyhow!("Could not write the audit entry"))
    }

    fn read(&self, line: &[u8]) -> Option<Value> {
        let mut line = hex::decode(line).ok()?;
        let (nonce, rest) = line.split_at_mut_checked(24)?;
        let (record, tag) = rest.split_at_mut_checked(rest.len().checked_sub(16)?)?;
        let nonce: XNonce = (&*nonce).try_into().ok()?;
        let tag: Tag = (&*tag).try_into().ok()?;
        XChaCha20Poly1305::new(self.key.as_ref().try_into().ok()?)
            .decrypt_inout_detached(&nonce, CONTEXT, (&mut *record).into(), &tag)
            .ok()?;
        serde_json::from_slice(record).ok()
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
        let record =
            serde_json::to_vec(&record).map_err(|_| anyhow!("Could not create the audit entry"))?;
        self.write(&record)
    }

    /// The newest entries first.
    pub fn history(&self, limit: usize) -> Result<Vec<Value>> {
        let mut file = File::open(&self.path)?;
        let start = file.metadata()?.len().saturating_sub(HISTORY_BYTES);
        file.seek(SeekFrom::Start(start))?;
        let mut bytes = Vec::new();
        file.read_to_end(&mut bytes)?;
        // A line cut off at the start does not decrypt and drops out.
        Ok(bytes
            .rsplit(|&byte| byte == b'\n')
            .filter_map(|line| self.read(line))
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

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn encrypts_entries_and_takes_over_the_old_log() {
        let folder = tempfile::tempdir().unwrap();
        let path = folder.path().join("audit.log");
        let old = folder.path().join("audit.jsonl");
        fs::write(
            &old,
            "{\"event\":\"added\",\"secret_names\":[\"alt-1\"]}\nkaputt\n",
        )
        .unwrap();
        let audit = Audit::open(&path, MasterKey::new([7; 32])).unwrap();
        audit.named(Event::Copied, "neu-1").unwrap();
        assert!(!old.exists());
        let text = fs::read_to_string(&path).unwrap();
        assert!(!text.contains("alt-1") && !text.contains("neu-1") && !text.contains('{'));

        let audit = Audit::open(&path, MasterKey::new([7; 32])).unwrap();
        let history = audit.history(10).unwrap();
        assert_eq!(history.len(), 2);
        assert_eq!(history[0]["secret_names"][0], "neu-1");
        assert_eq!(history[1]["secret_names"][0], "alt-1");

        let other = Audit::open(&path, MasterKey::new([8; 32])).unwrap();
        assert!(other.history(10).unwrap().is_empty());
        let changed = text.replacen(
            &text[60..61],
            if &text[60..61] == "0" { "1" } else { "0" },
            1,
        );
        fs::write(&path, changed).unwrap();
        assert!(audit.history(10).unwrap().len() < 2);
    }
}
