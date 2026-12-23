//! Secrets that stay in the user's password manager. The vault keeps only the
//! reference and fetches the value for the moment it is used.

use std::{
    io::Read,
    path::PathBuf,
    process::{Command, Stdio},
    sync::LazyLock,
    thread,
    time::{Duration, Instant},
};

use anyhow::{Context, Result, anyhow, ensure};
use regex::Regex;
use zeroize::Zeroizing;

use crate::{
    paths::{Paths, user},
    secret::SecretValue,
};

pub const SOURCE: &str = "1password";
const SCHEME: &str = "op://";
/// The user may have to unlock the password manager first.
const TIMEOUT: Duration = Duration::from_secs(90);
const LIMIT: u64 = 128 * 1024;

static REFERENCE: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r"\Aop://[^/\p{Cc}]+(?:/[^/\p{Cc}]+){2,3}\z").unwrap());

pub fn is_reference(value: &str) -> bool {
    value.starts_with(SCHEME)
}

fn program(paths: &Paths) -> Result<PathBuf> {
    if cfg!(feature = "testing") {
        return Ok(paths.base.join("op"));
    }
    let found = ["/opt/homebrew/bin/op", "/usr/local/bin/op"]
        .iter()
        .find_map(|path| std::fs::canonicalize(path).ok())
        .ok_or_else(|| {
            anyhow!("Das Befehlszeilenprogramm von 1Password fehlt: brew install 1password-cli")
        })?;
    crate::peer::verify(
        &found,
        false,
        r#"anchor apple generic and certificate leaf[subject.OU] = "2BUA8C4S2C""#,
    )
    .context("Das Programm „op“ stammt nicht von 1Password")?;
    Ok(found)
}

/// Asks 1Password for the value. It decides itself whether to ask the user.
pub fn fetch(reference: &str, paths: &Paths) -> Result<SecretValue> {
    ensure!(
        reference.len() <= 512 && REFERENCE.is_match(reference),
        "Ungültiger 1Password-Verweis. Er sieht so aus: op://Tresor/Eintrag/Feld"
    );
    let account = user()?;
    let mut child = Command::new(program(paths)?)
        .args(["read", "--no-newline", reference])
        .env_clear()
        .env("HOME", &account.home)
        .env("USER", &account.name)
        .env("PATH", "/usr/bin:/bin")
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .spawn()
        .map_err(|_| anyhow!("1Password konnte nicht gestartet werden"))?;
    let output = child
        .stdout
        .take()
        .ok_or_else(|| anyhow!("Interner Fehler"))?;
    let reader = thread::spawn(move || {
        // Reserved up front, so no half of the value stays behind in memory.
        let mut value = Zeroizing::new(String::with_capacity(LIMIT as usize + 1));
        output
            .take(LIMIT)
            .read_to_string(&mut value)
            .map(|_| value)
            .ok()
    });
    let deadline = Instant::now() + TIMEOUT;
    let status = loop {
        if let Some(status) = child.try_wait()? {
            break Some(status);
        }
        if Instant::now() >= deadline || crate::process::stopping() {
            let _ = child.kill();
            let _ = child.wait();
            break None;
        }
        thread::sleep(Duration::from_millis(20));
    };
    let value = reader.join().ok().flatten();
    // Its own message may name entries of other vaults, and agents read ours.
    value
        .filter(|value| status.is_some_and(|status| status.success()) && !value.is_empty())
        .map(SecretValue::new)
        .ok_or_else(|| {
            anyhow!(
                "1Password hat den Wert nicht geliefert. Ist die App entsperrt, die Befehlszeilen-Integration unter „Entwickler“ eingeschaltet und der Verweis richtig?"
            )
        })
}
