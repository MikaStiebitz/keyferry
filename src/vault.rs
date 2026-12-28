use std::{
    fs::{self, File, OpenOptions},
    io::{self, Read, Write},
    os::unix::fs::{MetadataExt, OpenOptionsExt},
    path::PathBuf,
    sync::Arc,
    thread,
    time::Duration,
};

use anyhow::{Result, anyhow, ensure};
use chacha20poly1305::{
    Tag, XChaCha20Poly1305, XNonce,
    aead::{AeadInOut, KeyInit},
};
use serde::{Deserialize, Serialize};
use time::OffsetDateTime;
use zeroize::Zeroizing;

use crate::{
    keychain::{MasterKey, random, random_id},
    secret::SecretValue,
};

const MAGIC: &[u8; 4] = b"KFV1";
const HEADER: usize = MAGIC.len() + 24;
/// As in `github::valid_name`.
const NAME_MAX: usize = 40;

pub type Permissions = std::collections::BTreeMap<String, String>;

/// Where a secret counts. Tells an agent which of several keys is the harmless one.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Deserialize, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum Environment {
    Development,
    Test,
    Staging,
    Production,
}

impl Environment {
    pub fn label(self) -> &'static str {
        match self {
            Self::Development => "Development",
            Self::Test => "Test",
            Self::Staging => "Staging",
            Self::Production => "Production",
        }
    }
}

#[derive(Clone, Debug, Deserialize, Serialize)]
pub struct SecretMetadata {
    pub id: String,
    pub name: String,
    pub provider: String,
    #[serde(with = "time::serde::rfc3339")]
    pub created_at: OffsetDateTime,
    #[serde(default, with = "time::serde::rfc3339::option")]
    pub expires_at: Option<OffsetDateTime>,
    #[serde(default)]
    pub requested_permissions: Permissions,
    #[serde(default)]
    pub resource_owner: Option<String>,
    #[serde(default)]
    pub note: Option<String>,
    #[serde(default)]
    pub project: Option<String>,
    #[serde(default)]
    pub environment: Option<Environment>,
    /// Set when the value stays in a password manager and `value` only refers to it.
    #[serde(default)]
    pub source: Option<String>,
}

/// Whole seconds keep the timestamps readable for every client.
pub fn now() -> OffsetDateTime {
    let now = OffsetDateTime::now_utc();
    now.replace_nanosecond(0).unwrap_or(now)
}

#[derive(Deserialize)]
pub struct Secret {
    #[serde(flatten)]
    pub metadata: SecretMetadata,
    pub value: SecretValue,
}

#[derive(Clone, Debug, Deserialize, Serialize)]
pub struct Approval {
    pub key: String,
    pub argv: Vec<String>,
    pub cwd: String,
    pub secret_ids: Vec<String>,
    #[serde(with = "time::serde::rfc3339")]
    pub created_at: OffsetDateTime,
}

#[derive(Deserialize, Default)]
struct Contents {
    secrets: Vec<Secret>,
    approvals: Vec<Approval>,
    #[serde(default)]
    full_auto: bool,
}

#[derive(Serialize)]
struct DiskSecret<'a> {
    #[serde(flatten)]
    metadata: &'a SecretMetadata,
    value: &'a str,
}

#[derive(Serialize)]
struct DiskContents<'a> {
    secrets: Vec<DiskSecret<'a>>,
    approvals: &'a [Approval],
    full_auto: bool,
}

#[derive(Default)]
struct ByteCount(usize);

impl Write for ByteCount {
    fn write(&mut self, data: &[u8]) -> io::Result<usize> {
        self.0 += data.len();
        Ok(data.len())
    }

    fn flush(&mut self) -> io::Result<()> {
        Ok(())
    }
}

pub struct Vault {
    path: PathBuf,
    key: MasterKey,
    secrets: Vec<Arc<Secret>>,
    approvals: Vec<Approval>,
    full_auto: bool,
    directory_sync_failed: bool,
}

impl Vault {
    pub fn open(path: PathBuf, key: MasterKey) -> Result<Self> {
        let contents: Contents = match OpenOptions::new()
            .read(true)
            .custom_flags(libc::O_NOFOLLOW | libc::O_NONBLOCK)
            .open(&path)
        {
            Ok(mut input) => {
                let metadata = input.metadata()?;
                ensure!(
                    metadata.is_file()
                        && metadata.uid() == unsafe { libc::geteuid() }
                        && metadata.mode() & 0o777 == 0o600,
                    "The vault file is not safe"
                );
                let mut file = Vec::new();
                input.read_to_end(&mut file)?;
                ensure!(
                    file.len() >= HEADER + 16 && file.starts_with(MAGIC),
                    "Invalid vault format"
                );
                let nonce: XNonce = file[4..HEADER].try_into()?;
                let tag: Tag = file[file.len() - 16..].try_into()?;
                let end = file.len() - 16;
                let cipher = XChaCha20Poly1305::new(key.as_ref().try_into()?);
                // The allocation becomes sensitive as soon as decryption starts.
                let mut plaintext = Zeroizing::new(file);
                cipher
                    .decrypt_inout_detached(
                        &nonce,
                        MAGIC,
                        (&mut plaintext[HEADER..end]).into(),
                        &tag,
                    )
                    .map_err(|_| anyhow!("The vault could not be authenticated"))?;
                serde_json::from_slice(&plaintext[HEADER..end])
                    .map_err(|_| anyhow!("Invalid vault content"))?
            }
            Err(error) if error.kind() == io::ErrorKind::NotFound => Contents::default(),
            Err(error) => return Err(error.into()),
        };
        Ok(Self {
            path,
            key,
            secrets: contents.secrets.into_iter().map(Arc::new).collect(),
            approvals: contents.approvals,
            full_auto: contents.full_auto,
            directory_sync_failed: false,
        })
    }

    pub fn ensure_available(&self) -> Result<()> {
        ensure!(
            !self.directory_sync_failed,
            "The vault must be reopened after a file system error"
        );
        Ok(())
    }

    pub fn secrets(&self) -> &[Arc<Secret>] {
        &self.secrets
    }

    /// Kept in here, because no other program can change it here.
    pub fn full_auto(&self) -> bool {
        self.full_auto
    }

    pub fn set_full_auto(&mut self, on: bool) -> Result<()> {
        let before = std::mem::replace(&mut self.full_auto, on);
        let saved = self.persist(&self.secrets.clone(), &self.approvals.clone());
        if saved.is_err() {
            self.full_auto = before;
        }
        saved
    }

    pub fn approvals(&self) -> &[Approval] {
        &self.approvals
    }

    pub fn has(&self, name: &str) -> bool {
        self.secrets.iter().any(|entry| entry.metadata.name == name)
    }

    pub fn insert(&mut self, secret: Secret) -> Result<()> {
        self.insert_all(vec![secret])
    }

    /// For values that exist only once: a name that is taken by now gets a number.
    /// Returns the names.
    pub fn insert_new(&mut self, mut secrets: Vec<Secret>) -> Result<Vec<String>> {
        let mut names: Vec<String> = Vec::new();
        for secret in &mut secrets {
            let wanted = &secret.metadata.name;
            let numbered = (2..).map(|number| {
                let end = format!("-{number}");
                let start = wanted
                    .chars()
                    .take(NAME_MAX - end.len())
                    .collect::<String>();
                format!("{}{end}", start.trim_end_matches('-'))
            });
            let free = std::iter::once(wanted.clone())
                .chain(numbered)
                .find(|name| !self.has(name) && !names.contains(name))
                .ok_or_else(|| anyhow!("No name is free"))?;
            secret.metadata.name.clone_from(&free);
            names.push(free);
        }
        self.insert_all(secrets)?;
        Ok(names)
    }

    /// All of them or none.
    fn insert_all(&mut self, secrets: Vec<Secret>) -> Result<()> {
        let mut next = self.secrets.clone();
        for secret in secrets {
            ensure!(
                next.iter()
                    .all(|entry| entry.metadata.name != secret.metadata.name),
                "This secret name is already taken"
            );
            next.push(Arc::new(secret));
        }
        // Services show a new key only once, so do not give up at the first hiccup.
        let approvals = self.approvals.clone();
        let mut saved = self.persist(&next, &approvals);
        for _ in 0..2 {
            if saved.is_ok() {
                break;
            }
            thread::sleep(Duration::from_millis(150));
            saved = self.persist(&next, &approvals);
        }
        saved?;
        self.secrets = next;
        Ok(())
    }

    /// Keeps the id, so approvals for this secret stay valid.
    /// Refuses if `old` is no longer what the vault holds.
    pub fn replace(&mut self, old: &Arc<Secret>, secret: Secret) -> Result<()> {
        let index = self
            .secrets
            .iter()
            .position(|entry| Arc::ptr_eq(entry, old))
            .ok_or_else(|| anyhow!("The secret has been changed or removed in the meantime"))?;
        let mut next = self.secrets.clone();
        next[index] = Arc::new(secret);
        self.persist(&next, &self.approvals.clone())?;
        self.secrets = next;
        Ok(())
    }

    pub fn remove(&mut self, id: &str) -> Result<()> {
        let mut next = self.secrets.clone();
        next.retain(|entry| entry.metadata.id != id);
        ensure!(
            next.len() != self.secrets.len(),
            "The secret was already removed"
        );
        let mut approvals = self.approvals.clone();
        approvals.retain(|approval| !approval.secret_ids.iter().any(|entry| entry == id));
        self.persist(&next, &approvals)?;
        self.secrets = next;
        self.approvals = approvals;
        Ok(())
    }

    pub fn remember(&mut self, approval: Approval) -> Result<()> {
        if self.approvals.iter().any(|entry| entry.key == approval.key) {
            return Ok(());
        }
        let mut next = self.approvals.clone();
        next.push(approval);
        self.persist(&self.secrets.clone(), &next)?;
        self.approvals = next;
        Ok(())
    }

    pub fn forget(&mut self, key: &str) -> Result<()> {
        let mut next = self.approvals.clone();
        next.retain(|entry| entry.key != key);
        ensure!(
            next.len() != self.approvals.len(),
            "The approval was already revoked"
        );
        self.persist(&self.secrets.clone(), &next)?;
        self.approvals = next;
        Ok(())
    }

    pub fn clear_approvals(&mut self) -> Result<()> {
        self.persist(&self.secrets.clone(), &[])?;
        self.approvals.clear();
        Ok(())
    }

    fn persist(&mut self, secrets: &[Arc<Secret>], approvals: &[Approval]) -> Result<()> {
        self.ensure_available()?;
        let contents = DiskContents {
            secrets: secrets
                .iter()
                .map(|secret| DiskSecret {
                    metadata: &secret.metadata,
                    value: secret.value.expose(),
                })
                .collect(),
            approvals,
            full_auto: self.full_auto,
        };
        let mut size = ByteCount::default();
        serde_json::to_writer(&mut size, &contents)
            .map_err(|_| anyhow!("Could not serialize the vault"))?;
        let mut plaintext = Zeroizing::new(Vec::with_capacity(size.0));
        serde_json::to_writer(&mut *plaintext, &contents)
            .map_err(|_| anyhow!("Could not serialize the vault"))?;
        let nonce: XNonce = (*random::<24>()?).into();
        let cipher = XChaCha20Poly1305::new(self.key.as_ref().try_into()?);
        let tag = cipher
            .encrypt_inout_detached(&nonce, MAGIC, plaintext.as_mut_slice().into())
            .map_err(|_| anyhow!("Could not encrypt the vault"))?;

        let parent = self
            .path
            .parent()
            .ok_or_else(|| anyhow!("Invalid vault path"))?;
        let directory = File::open(parent)?;
        let temp = parent.join(format!(".vault-{}", random_id()?));
        let mut file = OpenOptions::new()
            .write(true)
            .create_new(true)
            .mode(0o600)
            .open(&temp)?;
        let result = (|| -> io::Result<()> {
            file.write_all(MAGIC)?;
            file.write_all(&nonce)?;
            file.write_all(&plaintext)?;
            file.write_all(&tag)?;
            file.sync_all()?;
            fs::rename(&temp, &self.path)
        })();
        if result.is_err() {
            let _ = fs::remove_file(temp);
        }
        result?;
        if let Err(error) = directory.sync_all() {
            // The rename may already be durable. Refuse further access until restart.
            self.directory_sync_failed = true;
            return Err(error.into());
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn secret() -> Secret {
        let now = OffsetDateTime::now_utc();
        Secret {
            metadata: SecretMetadata {
                id: "a".repeat(32),
                name: "test".into(),
                provider: "github".into(),
                created_at: now,
                expires_at: Some(now + time::Duration::days(1)),
                requested_permissions: Permissions::new(),
                resource_owner: None,
                note: None,
                project: None,
                environment: None,
                source: None,
            },
            value: serde_json::from_str("\"private-value\"").unwrap(),
        }
    }

    #[test]
    fn round_trip_and_authentication() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("vault.bin");
        let mut vault = Vault::open(path.clone(), Zeroizing::new([7; 32])).unwrap();
        vault.insert(secret()).unwrap();
        let restored = Vault::open(path.clone(), Zeroizing::new([7; 32])).unwrap();
        assert_eq!(restored.secrets()[0].value.expose(), "private-value");
        assert_eq!(restored.secrets()[0].metadata.name, "test");
        let mut bytes = fs::read(&path).unwrap();
        bytes[HEADER] ^= 1;
        fs::write(&path, bytes).unwrap();
        assert!(Vault::open(path, Zeroizing::new([7; 32])).is_err());
    }

    #[test]
    fn removes_only_approvals_that_refer_to_the_secret() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("vault.bin");
        let mut vault = Vault::open(path.clone(), Zeroizing::new([7; 32])).unwrap();
        vault.insert(secret()).unwrap();
        let approval = Approval {
            key: "first".into(),
            argv: vec!["program".into()],
            cwd: "/tmp".into(),
            secret_ids: vec!["a".repeat(32)],
            created_at: OffsetDateTime::now_utc(),
        };
        vault.remember(approval.clone()).unwrap();
        let mut second = secret();
        second.metadata.id = "b".repeat(32);
        second.metadata.name = "second".into();
        vault.insert(second).unwrap();
        vault
            .remember(Approval {
                key: "second".into(),
                secret_ids: vec!["b".repeat(32)],
                ..approval
            })
            .unwrap();
        vault.remove(&"a".repeat(32)).unwrap();
        let restored = Vault::open(path, Zeroizing::new([7; 32])).unwrap();
        assert_eq!(restored.secrets().len(), 1);
        assert_eq!(restored.approvals().len(), 1);
        assert_eq!(restored.approvals()[0].key, "second");
    }

    #[test]
    fn failed_write_leaves_state_unchanged() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("vault.bin");
        let mut vault = Vault::open(path.clone(), Zeroizing::new([7; 32])).unwrap();
        vault.insert(secret()).unwrap();
        fs::remove_file(&path).unwrap();
        fs::create_dir(&path).unwrap();
        assert!(vault.remove(&"a".repeat(32)).is_err());
        assert_eq!(vault.secrets().len(), 1);
        assert_eq!(fs::read_dir(dir.path()).unwrap().count(), 1);
    }
}
