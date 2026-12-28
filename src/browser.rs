//! Where requests open. By default that is the browser the user has chosen in
//! macOS: they are signed in there, and nothing has to be set up. Keyferry only
//! opens the page. With its extension in the user's Chrome it can also fill in
//! the form and take the key from the page. The third way is a Chrome of its own.

use std::{
    fs,
    path::{Path, PathBuf},
    process::{Command, Stdio},
    thread,
    time::Duration,
};

use anyhow::{Result, anyhow, ensure};
use serde::{Deserialize, Serialize};

use crate::{native_host, paths::Paths};

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Browser {
    /// Whatever opens web pages on this Mac.
    Default,
    /// The user's Chrome. The user adds the extension there by hand, and it
    /// stays idle in every other tab.
    Chrome,
    /// A Chrome with a profile of its own.
    Own,
}

pub struct Choice {
    /// Lets the user's Chrome talk to Keyferry.
    manifest: PathBuf,
    seen: PathBuf,
    own: PathBuf,
}

/// The page of the extension that takes a request, or says that all is well.
pub fn page() -> String {
    format!("{}open.html", native_host::origin())
}

fn remove(file: &Path) -> Result<()> {
    match fs::remove_file(file) {
        Err(error) if error.kind() != std::io::ErrorKind::NotFound => Err(error.into()),
        _ => Ok(()),
    }
}

/// Opens an address like a click on a link does. Right after an update of the
/// browser macOS may refuse at first.
fn open(arguments: &[&str]) -> Result<()> {
    let mut tries = 3;
    loop {
        tries -= 1;
        match open_once(arguments) {
            Err(_) if tries > 0 => thread::sleep(Duration::from_millis(400)),
            result => return result,
        }
    }
}

fn open_once(arguments: &[&str]) -> Result<()> {
    #[cfg(not(feature = "testing"))]
    let mut command = Command::new("/usr/bin/open");
    // Tests must never reach the real browser of whoever runs them.
    #[cfg(feature = "testing")]
    let mut command = Command::new(
        std::env::var_os("KEYFERRY_TEST_OPEN")
            .ok_or_else(|| anyhow!("Tests need KEYFERRY_TEST_OPEN"))?,
    );
    let done = command
        .args(arguments)
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .status()
        .map_err(|_| anyhow!("Could not open the browser"))?;
    ensure!(done.success(), "Could not open the browser");
    Ok(())
}

pub fn open_default(url: &str) -> Result<()> {
    open(&[url])
}

/// Opens a page of the extension, which then asks for the real address. That
/// way the extension knows which tab is meant.
pub fn open_extension() -> Result<()> {
    open_chrome(&page())
}

/// Opens an address in the user's Chrome, whatever their default browser is.
pub fn open_chrome(url: &str) -> Result<()> {
    open(&["-b", "com.google.Chrome", url])
}

impl Choice {
    pub fn new(paths: &Paths) -> Result<Self> {
        let chrome = paths
            .home()?
            .join("Library/Application Support/Google/Chrome");
        Ok(Self {
            manifest: native_host::manifest(&chrome),
            seen: paths.base.join("everyday-chrome"),
            own: paths.base.join("own-chrome"),
        })
    }

    pub fn get(&self) -> Browser {
        if self.manifest.is_file() {
            Browser::Chrome
        } else if self.own.is_file() {
            Browser::Own
        } else {
            Browser::Default
        }
    }

    pub fn set(&self, browser: Browser, binary: &Path) -> Result<()> {
        if browser == Browser::Chrome {
            native_host::allow(&self.manifest, binary)?;
        } else {
            remove(&self.manifest)?;
            remove(&self.seen)?;
        }
        if browser == Browser::Own {
            fs::write(&self.own, b"")?;
        } else {
            remove(&self.own)?;
        }
        Ok(())
    }

    /// Whether the extension in the user's Chrome has said hello, and answered since.
    pub fn connected(&self) -> bool {
        self.manifest.is_file() && fs::read(&self.seen).is_ok_and(|seen| seen.is_empty())
    }

    /// Whether it has ever said hello, so that it is worth asking again.
    pub fn known(&self) -> bool {
        self.manifest.is_file() && self.seen.is_file()
    }

    /// The extension answered.
    pub fn found(&self) {
        let _ = fs::write(&self.seen, b"");
    }

    /// It did not. The next request asks it again.
    pub fn lost(&self) {
        let _ = fs::write(&self.seen, b"lost");
    }
}
