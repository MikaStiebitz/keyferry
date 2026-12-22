use std::{io, os::unix::ffi::OsStrExt, path::Path};

use anyhow::{Result, anyhow, ensure};
use security_framework::os::macos::keychain::SecKeychain;
use security_framework_sys::base::errSecItemNotFound;
use sha2::{Digest, Sha256};
use zeroize::Zeroizing;

#[cfg(not(feature = "testing"))]
const SERVICE: &str = "dev.keyferry.master-key";
#[cfg(feature = "testing")]
const SERVICE: &str = "dev.keyferry.testing.master-key";

pub type MasterKey = Zeroizing<[u8; 32]>;

pub fn random<const N: usize>() -> Result<Zeroizing<[u8; N]>> {
    let mut bytes = Zeroizing::new([0; N]);
    getrandom::fill(bytes.as_mut()).map_err(|_| anyhow!("Zufallsquelle nicht verfügbar"))?;
    Ok(bytes)
}

pub fn random_id() -> Result<String> {
    Ok(hex::encode(random::<16>()?.as_ref()))
}

/// The login keychain and the entry that belongs to this vault.
fn place(vault: &Path) -> Result<(SecKeychain, String)> {
    let account = hex::encode(&Sha256::digest(vault.as_os_str().as_bytes())[..16]);
    let keychain = SecKeychain::open(
        crate::paths::user()?
            .home
            .join("Library/Keychains/login.keychain-db"),
    )
    .map_err(|error| anyhow!("Anmeldeschlüsselbund nicht verfügbar ({})", error.code()))?;
    Ok((keychain, account))
}

/// Without this key the vault file is unreadable for good.
pub fn delete(vault: &Path) -> Result<()> {
    let (keychain, account) = place(vault)?;
    match keychain.find_generic_password(SERVICE, &account) {
        Ok((_, item)) => item.delete(),
        Err(error) if error.code() == errSecItemNotFound => return Ok(()),
        Err(error) => {
            return Err(anyhow!(
                "Schlüsselbund konnte nicht gelesen werden ({})",
                error.code()
            ));
        }
    }
    match keychain.find_generic_password(SERVICE, &account) {
        Err(error) if error.code() == errSecItemNotFound => Ok(()),
        _ => Err(anyhow!("Hauptschlüssel konnte nicht gelöscht werden")),
    }
}

pub fn load_or_create(vault: &Path) -> Result<MasterKey> {
    let (keychain, account) = place(vault)?;
    let found = match keychain.find_generic_password(SERVICE, &account) {
        Ok((password, _)) => {
            ensure!(
                password.len() == 32,
                "Ungültiger Schlüssel im Schlüsselbund"
            );
            let mut key = Zeroizing::new([0; 32]);
            key.copy_from_slice(&password);
            Some(key)
        }
        Err(error) if error.code() == errSecItemNotFound => None,
        Err(error) => {
            return Err(anyhow!(
                "Schlüsselbund konnte nicht gelesen werden ({})",
                error.code()
            ));
        }
    };
    initialize(vault, found, |key| {
        keychain
            .add_generic_password(SERVICE, &account, key)
            .map_err(|error| {
                anyhow!(
                    "Schlüssel konnte nicht gespeichert werden ({})",
                    error.code()
                )
            })
    })
}

fn initialize(
    vault: &Path,
    found: Option<MasterKey>,
    save: impl FnOnce(&[u8]) -> Result<()>,
) -> Result<MasterKey> {
    if let Some(key) = found {
        return Ok(key);
    }
    match vault.symlink_metadata() {
        Err(error) if error.kind() == io::ErrorKind::NotFound => (),
        Err(error) => return Err(error.into()),
        Ok(_) => return Err(anyhow!("Tresor vorhanden, Hauptschlüssel fehlt")),
    }
    let key = random::<32>()?;
    save(key.as_ref())?;
    Ok(key)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn missing_key_with_existing_vault_is_fatal() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("vault.bin");
        std::fs::write(&path, b"existing").unwrap();
        assert!(initialize(&path, None, |_| panic!("must not create a key")).is_err());
    }
}
