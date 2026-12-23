use std::{
    fs::{self, File, OpenOptions},
    io::{self, Read, Write},
    os::unix::fs::{MetadataExt, OpenOptionsExt},
    path::PathBuf,
    sync::Arc,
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

pub type Permissions = std::collections::BTreeMap<String, String>;

/// Where a secret counts. Tells an agent which of several keys is the harmless one.
#[derive(Clone, Copy, Debug, Deserialize, Serialize)]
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
            Self::Development => "Entwicklung",
            Self::Test => "Test",
            Self::Staging => "Staging",
            Self::Production => "Produktion",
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
                    "Unsichere Tresordatei"
                );
                let mut file = Vec::new();
                input.read_to_end(&mut file)?;
                ensure!(
                    file.len() >= HEADER + 16 && file.starts_with(MAGIC),
                    "Ungültiges Tresorformat"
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
                    .map_err(|_| anyhow!("Tresor konnte nicht authentifiziert werden"))?;
                serde_json::from_slice(&plaintext[HEADER..end])
                    .map_err(|_| anyhow!("Ungültiger Tresorinhalt"))?
            }
            Err(error) if error.kind() == io::ErrorKind::NotFound => Contents::default(),
            Err(error) => return Err(error.into()),
        };
        Ok(Self {
            path,
            key,
            secrets: contents.secrets.into_iter().map(Arc::new).collect(),
            approvals: contents.approvals,
            directory_sync_failed: false,
        })
    }

    pub fn ensure_available(&self) -> Result<()> {
        ensure!(
            !self.directory_sync_failed,
            "Tresor muss nach einem Dateisystemfehler neu geöffnet werden"
        );
        Ok(())
    }

    pub fn secrets(&self) -> &[Arc<Secret>] {
        &self.secrets
    }

    pub fn approvals(&self) -> &[Approval] {
        &self.approvals
    }

    pub fn insert(&mut self, secret: Secret) -> Result<()> {
        ensure!(
            !self
                .secrets
                .iter()
                .any(|entry| entry.metadata.name == secret.metadata.name),
            "Secret-Name bereits vergeben"
        );
        let secret = Arc::new(secret);
        let mut next = self.secrets.clone();
        next.push(Arc::clone(&secret));
        self.persist(&next, &self.approvals.clone())?;
        self.secrets.push(secret);
        Ok(())
    }

    /// Keeps the id, so approvals for this secret stay valid.
    /// Refuses if `old` is no longer what the vault holds.
    pub fn replace(&mut self, old: &Arc<Secret>, secret: Secret) -> Result<()> {
        let index = self
            .secrets
            .iter()
            .position(|entry| Arc::ptr_eq(entry, old))
            .ok_or_else(|| anyhow!("Secret wurde inzwischen geändert oder entfernt"))?;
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
            "Secret wurde bereits entfernt"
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
            "Freigabe wurde bereits entzogen"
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
        };
        let mut size = ByteCount::default();
        serde_json::to_writer(&mut size, &contents)
            .map_err(|_| anyhow!("Tresor konnte nicht serialisiert werden"))?;
        let mut plaintext = Zeroizing::new(Vec::with_capacity(size.0));
        serde_json::to_writer(&mut *plaintext, &contents)
            .map_err(|_| anyhow!("Tresor konnte nicht serialisiert werden"))?;
        let nonce: XNonce = (*random::<24>()?).into();
        let cipher = XChaCha20Poly1305::new(self.key.as_ref().try_into()?);
        let tag = cipher
            .encrypt_inout_detached(&nonce, MAGIC, plaintext.as_mut_slice().into())
            .map_err(|_| anyhow!("Tresor konnte nicht verschlüsselt werden"))?;

        let parent = self
            .path
            .parent()
            .ok_or_else(|| anyhow!("Ungültiger Tresorpfad"))?;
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
