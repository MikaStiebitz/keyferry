//! Writes secrets into a `.env` file. The daemon does it, so the agent that asks for
//! it never has a value in its hands.

use std::{
    ffi::OsStr,
    fs::{self, OpenOptions},
    io::{self, Read, Write},
    os::unix::fs::{MetadataExt, OpenOptionsExt},
    path::{Path, PathBuf},
};

use anyhow::{Context, Result, anyhow, ensure};
use zeroize::Zeroizing;

use crate::keychain::random_id;

const SIZE_MAX: u64 = 256 * 1024;
/// These are meant to be committed and shared.
const SHARED: &[&str] = &["example", "sample", "template", "dist", "defaults"];

/// `.env`, `.env.local`, `shop.env` or `.dev.vars`. No other file is ever written.
pub fn is_env_file(name: &str) -> bool {
    let name = name.to_ascii_lowercase();
    let fits = name == ".env"
        || name == ".dev.vars"
        || name.starts_with(".env.")
        || name.starts_with(".dev.vars.")
        || name.ends_with(".env");
    fits && !name.split('.').any(|part| SHARED.contains(&part))
}

/// The file behind the path, with the links of its folders resolved.
pub fn target(path: &str) -> Result<PathBuf> {
    let path = Path::new(path);
    ensure!(path.is_absolute(), "The path must be absolute");
    let name = path.file_name().and_then(OsStr::to_str).unwrap_or_default();
    ensure!(
        is_env_file(name),
        "Only .env files and .dev.vars are written, and no example files"
    );
    let folder = path
        .parent()
        .and_then(|folder| fs::canonicalize(folder).ok())
        .ok_or_else(|| anyhow!("The folder of the file does not exist"))?;
    ensure!(
        fs::metadata(&folder)
            .is_ok_and(|found| found.is_dir() && found.uid() == unsafe { libc::geteuid() }),
        "Only a folder of the user can be written to"
    );
    let file = folder.join(name);
    ensure!(file.to_str().is_some(), "The path must be UTF-8");
    Ok(file)
}

/// What is in the file, nothing if there is none.
pub fn read(file: &Path) -> Result<Zeroizing<String>> {
    let opened = OpenOptions::new()
        .read(true)
        .custom_flags(libc::O_NOFOLLOW | libc::O_NONBLOCK)
        .open(file);
    let mut opened = match opened {
        Ok(opened) => opened,
        Err(error) if error.kind() == io::ErrorKind::NotFound => return Ok(Zeroizing::default()),
        Err(error) => return Err(refused(error, "The file cannot be opened")),
    };
    let found = opened.metadata()?;
    ensure!(
        found.is_file() && found.uid() == unsafe { libc::geteuid() } && found.nlink() == 1,
        "Only a regular file of the user can be written, no link"
    );
    ensure!(found.len() <= SIZE_MAX, "The file is too large");
    let mut text = Zeroizing::new(String::with_capacity(found.len() as usize + 1));
    opened
        .read_to_string(&mut text)
        .map_err(|_| anyhow!("The file is not a text file"))?;
    Ok(text)
}

/// Replaces the file in one step. Only the user can read the new one.
pub fn write(file: &Path, text: &str) -> Result<()> {
    let name = file.file_name().and_then(OsStr::to_str).unwrap_or_default();
    // The name ends like the file, so that lines such as `.env*` in .gitignore cover it.
    let draft = file.with_file_name(format!("{name}.{}.{name}", random_id()?));
    let result = OpenOptions::new()
        .write(true)
        .create_new(true)
        .mode(0o600)
        .open(&draft)
        .and_then(|mut opened| {
            opened.write_all(text.as_bytes())?;
            opened.sync_all()
        })
        .and_then(|()| fs::rename(&draft, file));
    if result.is_err() {
        let _ = fs::remove_file(&draft);
    }
    result.map_err(|error| refused(error, "Could not write the file"))
}

fn refused(error: io::Error, what: &'static str) -> anyhow::Error {
    if error.kind() == io::ErrorKind::PermissionDenied {
        return anyhow!(
            "{what}: macOS does not let Keyferry into this folder. Allow it under System Settings > Privacy & Security > Files and Folders"
        );
    }
    Err::<(), _>(error).context(what).unwrap_err()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn writes_env_files_and_nothing_else() {
        for name in [
            ".env",
            ".env.local",
            "shop.env",
            ".dev.vars",
            ".env.production",
        ] {
            assert!(is_env_file(name), "{name}");
        }
        for name in [
            ".zshrc",
            "env",
            ".envrc",
            "config.json",
            ".env.example",
            "example.env",
            ".env.local.sample",
        ] {
            assert!(!is_env_file(name), "{name}");
        }
        let folder = tempfile::tempdir().unwrap();
        let path = folder.path().join(".env");
        let file = target(path.to_str().unwrap()).unwrap();
        assert!(read(&file).unwrap().is_empty());
        write(&file, "A=1\n").unwrap();
        assert_eq!(read(&file).unwrap().as_str(), "A=1\n");
        assert_eq!(fs::metadata(&file).unwrap().mode() & 0o777, 0o600);
        assert_eq!(fs::read_dir(folder.path()).unwrap().count(), 1);

        let other = folder.path().join("other");
        fs::write(&other, "keep").unwrap();
        fs::remove_file(&file).unwrap();
        std::os::unix::fs::symlink(&other, &file).unwrap();
        assert!(read(&file).is_err());
        assert!(target("relative/.env").is_err());
        assert!(target("/no/such/folder/.env").is_err());
    }
}
