//! The Chrome that the user browses with, and in which they are signed in
//! already. Keyferry does not control it: it only asks it to open one page. The
//! user adds the extension there by hand, and it stays idle in every other tab.

use std::{
    fs,
    path::{Path, PathBuf},
    process::{Command, Stdio},
};

use anyhow::{Result, anyhow, ensure};
use serde::Serialize;

use crate::{native_host, paths::Paths};

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum State {
    Off,
    /// Chrome may talk to Keyferry, but the extension has not said hello yet.
    Waiting,
    Ready,
}

pub struct Everyday {
    manifest: PathBuf,
    seen: PathBuf,
}

/// The page of the extension that takes a request, or says that all is well.
pub fn page() -> String {
    format!("{}open.html", native_host::origin())
}

impl Everyday {
    pub fn new(paths: &Paths) -> Result<Self> {
        let chrome = paths
            .home()?
            .join("Library/Application Support/Google/Chrome");
        Ok(Self {
            manifest: native_host::manifest(&chrome),
            seen: paths.base.join("everyday-chrome"),
        })
    }

    pub fn state(&self) -> State {
        match (self.manifest.is_file(), self.seen.is_file()) {
            (false, _) => State::Off,
            (true, false) => State::Waiting,
            (true, true) => State::Ready,
        }
    }

    pub fn turn_on(&self, binary: &Path) -> Result<()> {
        native_host::allow(&self.manifest, binary)
    }

    pub fn turn_off(&self) -> Result<()> {
        for file in [&self.manifest, &self.seen] {
            match fs::remove_file(file) {
                Err(error) if error.kind() != std::io::ErrorKind::NotFound => {
                    return Err(error.into());
                }
                _ => (),
            }
        }
        Ok(())
    }

    /// The extension answered.
    pub fn found(&self) {
        let _ = fs::write(&self.seen, b"");
    }

    /// It did not. Until it says hello again, Keyferry uses its own Chrome.
    pub fn lost(&self) {
        let _ = fs::remove_file(&self.seen);
    }

    /// Opens a page of the extension, which then asks for the real address. That
    /// way the extension knows which tab is meant.
    pub fn open(&self) -> Result<()> {
        #[cfg(not(feature = "testing"))]
        let mut command = {
            let mut command = Command::new("/usr/bin/open");
            command.args(["-b", "com.google.Chrome"]);
            command
        };
        // Tests must never reach the real Chrome of whoever runs them.
        #[cfg(feature = "testing")]
        let mut command = Command::new(
            std::env::var_os("KEYFERRY_TEST_OPEN")
                .ok_or_else(|| anyhow!("Tests need KEYFERRY_TEST_OPEN"))?,
        );
        let done = command
            .arg(page())
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .status()
            .map_err(|_| anyhow!("Could not open Chrome"))?;
        ensure!(done.success(), "Could not open Chrome");
        Ok(())
    }
}
