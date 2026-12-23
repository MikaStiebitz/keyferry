use std::{
    ffi::OsStr,
    fs::{DirBuilder, File},
    io::{self, BufRead, BufReader, Write},
    os::{
        fd::AsRawFd,
        unix::{
            ffi::OsStrExt,
            fs::{DirBuilderExt, MetadataExt},
        },
    },
    path::Path,
    thread,
    time::{Duration, Instant},
};

use anyhow::{Result, anyhow, ensure};
use serde_json::{Value, json};
use url::Url;

use crate::{
    paths::{Paths, user},
    peer,
    process::{self, Child, Spawn, c_string, environment},
};

pub const APP: &str = "/Applications/Google Chrome.app";
const EXECUTABLE: &str = "/Applications/Google Chrome.app/Contents/MacOS/Google Chrome";
// A cold start of Chrome on a busy machine takes well over eight seconds.
const REPLY_TIMEOUT: Duration = Duration::from_secs(30);
const MESSAGE_LIMIT: usize = 1024 * 1024;

#[derive(Default)]
pub struct Chrome {
    session: Option<Session>,
    looked: Option<Instant>,
}

impl Chrome {
    pub fn open(&mut self, paths: &Paths, url: &Url) -> Result<()> {
        self.live_pid()?;
        let result = if let Some(session) = self.session.as_mut() {
            session.create_tab(url)
        } else {
            Session::start(paths, url).map(|session| self.session = Some(session))
        };
        if result.is_err() {
            self.close();
        }
        result
    }

    pub fn running(&self) -> bool {
        self.session.is_some()
    }

    pub fn live_pid(&mut self) -> Result<Option<libc::pid_t>> {
        if let Some(session) = self.session.as_ref() {
            if !session.child.exited()? {
                return Ok(Some(session.child.pid()));
            }
            self.session.take();
        }
        Ok(None)
    }

    /// Chrome keeps running on macOS after its last window is closed. A window
    /// with nothing but empty tabs counts as closed: the page is gone.
    /// Asks at most once a second and says no when in doubt.
    pub fn without_window(&mut self) -> bool {
        if self
            .looked
            .is_some_and(|at| at.elapsed() < Duration::from_secs(1))
        {
            return false;
        }
        self.looked = Some(Instant::now());
        self.session.as_mut().is_some_and(|session| {
            session
                .call(
                    "Target.getTargets",
                    json!({"filter":[{"type":"page"}]}),
                    Duration::from_secs(1),
                )
                .is_ok_and(|reply| {
                    reply["targetInfos"].as_array().is_some_and(|pages| {
                        pages.iter().all(|page| {
                            page["url"]
                                .as_str()
                                .is_some_and(|url| url.starts_with("chrome://new"))
                        })
                    })
                })
        })
    }

    pub fn close(&mut self) {
        if let Some(mut session) = self.session.take() {
            let _ = session.call("Browser.close", json!({}), Duration::from_secs(1));
            let deadline = Instant::now() + Duration::from_secs(1);
            while Instant::now() < deadline && matches!(session.child.exited(), Ok(false)) {
                thread::sleep(Duration::from_millis(20));
            }
        }
    }
}

struct Session {
    child: Child,
    commands: File,
    replies: BufReader<File>,
    next_id: u64,
}

impl Session {
    fn start(paths: &Paths, url: &Url) -> Result<Self> {
        let extension = paths
            .extension
            .canonicalize()
            .map_err(|_| anyhow!("The Chrome extension is missing"))?;
        ensure!(
            extension == paths.base.canonicalize()?.join("extension") && extension.is_dir(),
            "Invalid extension path"
        );
        for folder in [&paths.chrome_profile, &paths.incoming] {
            match DirBuilder::new().mode(0o700).create(folder) {
                Ok(()) => (),
                Err(error) if error.kind() == io::ErrorKind::AlreadyExists => (),
                Err(_) => return Err(anyhow!("Could not create a folder for Chrome")),
            }
            let found = folder.symlink_metadata()?;
            ensure!(
                found.is_dir()
                    && found.uid() == unsafe { libc::geteuid() }
                    && found.mode() & 0o777 == 0o700,
                "The Chrome profile is not safe"
            );
        }
        let profile = paths
            .chrome_profile
            .to_str()
            .ok_or_else(|| anyhow!("Invalid Chrome profile path"))?;
        let extension = extension
            .to_str()
            .ok_or_else(|| anyhow!("Invalid extension path"))?;
        let program = Path::new(EXECUTABLE);
        let mut argv = vec![
            c_string(EXECUTABLE)?,
            c_string(&format!("--user-data-dir={profile}"))?,
        ];
        for flag in [
            "--no-first-run",
            "--no-default-browser-check",
            "--remote-debugging-pipe",
            "--enable-unsafe-extension-debugging",
            "about:blank",
        ] {
            argv.push(c_string(flag)?);
        }
        #[cfg(feature = "testing")]
        if let Some(extra) = std::env::var_os("KEYFERRY_TEST_CHROME_ARGS") {
            let extra: Vec<String> = serde_json::from_slice(extra.as_os_str().as_bytes())
                .map_err(|_| anyhow!("Invalid Chrome test arguments"))?;
            for argument in extra {
                argv.push(c_string(&argument)?);
            }
        }
        let account = user()?;
        let temporary = std::env::temp_dir();
        let env = [
            ("PATH", OsStr::new("/usr/bin:/bin:/usr/sbin:/sbin")),
            ("HOME", account.home.as_os_str()),
            ("USER", &account.name),
            ("LOGNAME", &account.name),
            ("TMPDIR", temporary.as_os_str()),
        ]
        .into_iter()
        .map(|(name, value)| environment(name.as_bytes(), value.as_bytes()))
        .collect::<Result<Vec<_>>>()?;
        // The native host inherits this and must find the same test directory.
        #[cfg(feature = "testing")]
        let env = env
            .into_iter()
            .chain([environment(
                b"KEYFERRY_HOME",
                paths.base.as_os_str().as_bytes(),
            )?])
            .collect::<Vec<_>>();
        let (command_read, commands) = process::pipe()?;
        let (replies, reply_write) = process::pipe()?;
        process::nonblocking(&commands)?;
        process::nonblocking(&replies)?;
        let child = Spawn {
            program,
            argv: &argv,
            cwd: None,
            env: &env,
            descriptors: &[(command_read.as_raw_fd(), 3), (reply_write.as_raw_fd(), 4)],
        }
        .start(|| peer::verify_chrome(Path::new(APP)))?;
        drop(command_read);
        drop(reply_write);
        let mut session = Self {
            child,
            commands,
            replies: BufReader::new(replies),
            next_id: 0,
        };
        let loaded = session.call(
            "Extensions.loadUnpacked",
            json!({"path": extension}),
            REPLY_TIMEOUT,
        )?;
        ensure!(
            loaded["id"].as_str().is_some_and(|id| !id.is_empty()),
            "The Chrome extension was not loaded"
        );
        // Some services hand out a key only as a file, and only once.
        session.call(
            "Browser.setDownloadBehavior",
            json!({"behavior": "allow", "downloadPath": paths.incoming}),
            REPLY_TIMEOUT,
        )?;
        let deadline = Instant::now() + REPLY_TIMEOUT;
        let blank = loop {
            let remaining = deadline.saturating_duration_since(Instant::now());
            ensure!(
                !remaining.is_zero(),
                "The empty Chrome start page is missing"
            );
            let tabs = session.call(
                "Target.getTargets",
                json!({"filter":[{"type":"page"}]}),
                remaining,
            )?;
            if let Some(id) = tabs["targetInfos"]
                .as_array()
                .and_then(|tabs| tabs.iter().find(|tab| tab["url"] == "about:blank"))
                .and_then(|tab| tab["targetId"].as_str())
            {
                break id.to_owned();
            }
        };
        session.create_tab(url)?;
        let closed = session.call(
            "Target.closeTarget",
            json!({"targetId": blank}),
            REPLY_TIMEOUT,
        )?;
        ensure!(
            closed["success"] == true,
            "Could not close the empty Chrome start page"
        );
        Ok(session)
    }

    fn create_tab(&mut self, url: &Url) -> Result<()> {
        let result = self.call(
            "Target.createTarget",
            json!({"url": url.as_str()}),
            REPLY_TIMEOUT,
        )?;
        ensure!(
            result["targetId"].as_str().is_some_and(|id| !id.is_empty()),
            "Could not open a Chrome tab"
        );
        Ok(())
    }

    fn call(&mut self, method: &'static str, params: Value, timeout: Duration) -> Result<Value> {
        self.next_id += 1;
        let id = self.next_id;
        let mut message =
            serde_json::to_vec(&json!({"id": id, "method": method, "params": params}))
                .map_err(|_| anyhow!("Could not create the message for Chrome"))?;
        message.push(0);
        let deadline = Instant::now() + timeout;
        let mut pending = message.as_slice();
        while !pending.is_empty() {
            ensure!(
                method == "Browser.close" || !process::stopping(),
                "The daemon is shutting down"
            );
            ensure!(Instant::now() < deadline, "Chrome took too long");
            match self.commands.write(pending) {
                Ok(0) => return Err(anyhow!("The connection to Chrome was closed")),
                Ok(count) => pending = &pending[count..],
                Err(error) if error.kind() == io::ErrorKind::WouldBlock => {
                    wait(&self.commands, libc::POLLOUT, deadline)?
                }
                Err(error) if error.kind() == io::ErrorKind::Interrupted => continue,
                Err(_) => return Err(anyhow!("Could not send the message to Chrome")),
            }
        }
        let mut frame = Vec::new();
        loop {
            ensure!(
                method == "Browser.close" || !process::stopping(),
                "The daemon is shutting down"
            );
            ensure!(Instant::now() < deadline, "Chrome took too long");
            let chunk = match self.replies.fill_buf() {
                Ok([]) => return Err(anyhow!("The connection to Chrome was closed")),
                Ok(chunk) => chunk,
                Err(error) if error.kind() == io::ErrorKind::WouldBlock => {
                    wait(self.replies.get_ref(), libc::POLLIN, deadline)?;
                    continue;
                }
                Err(error) if error.kind() == io::ErrorKind::Interrupted => continue,
                Err(_) => return Err(anyhow!("Could not read the reply from Chrome")),
            };
            let delimiter = chunk.iter().position(|byte| *byte == 0);
            let take = delimiter.unwrap_or(chunk.len());
            ensure!(
                frame.len() + take <= MESSAGE_LIMIT,
                "The reply from Chrome is too large"
            );
            frame.extend_from_slice(&chunk[..take]);
            self.replies
                .consume(take + usize::from(delimiter.is_some()));
            if delimiter.is_some() {
                let response: Value = serde_json::from_slice(&frame)
                    .map_err(|_| anyhow!("Invalid reply from Chrome"))?;
                if response["id"].as_u64() == Some(id) {
                    return response
                        .get("result")
                        .cloned()
                        .ok_or_else(|| anyhow!("Chrome rejected the command"));
                }
                frame.clear();
            }
        }
    }
}

fn wait(file: &File, event: libc::c_short, deadline: Instant) -> Result<()> {
    let timeout = deadline.saturating_duration_since(Instant::now());
    ensure!(!timeout.is_zero(), "Chrome took too long");
    process::poll(
        file.as_raw_fd(),
        event,
        timeout.as_millis().clamp(1, 100) as i32,
    )?;
    Ok(())
}
