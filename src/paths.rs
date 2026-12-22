use std::{
    ffi::{CStr, OsStr, OsString},
    fs::{self, DirBuilder, File, OpenOptions},
    io,
    os::{
        fd::AsRawFd,
        unix::{
            ffi::{OsStrExt, OsStringExt},
            fs::{DirBuilderExt, MetadataExt, OpenOptionsExt},
        },
    },
    path::PathBuf,
    ptr,
};

use anyhow::{Context, Result, ensure};

pub struct User {
    pub home: PathBuf,
    pub name: OsString,
}

pub fn user() -> Result<User> {
    let mut buffer = vec![0; 16384];
    let mut entry = std::mem::MaybeUninit::<libc::passwd>::uninit();
    let mut found = ptr::null_mut();
    let status = unsafe {
        libc::getpwuid_r(
            libc::geteuid(),
            entry.as_mut_ptr(),
            buffer.as_mut_ptr(),
            buffer.len(),
            &mut found,
        )
    };
    ensure!(
        status == 0 && !found.is_null(),
        "Benutzerkonto nicht gefunden"
    );
    let entry = unsafe { entry.assume_init() };
    let copy = |ptr| OsString::from_vec(unsafe { CStr::from_ptr(ptr) }.to_bytes().to_vec());
    Ok(User {
        home: copy(entry.pw_dir).into(),
        name: copy(entry.pw_name),
    })
}

pub struct Paths {
    pub base: PathBuf,
    pub vault: PathBuf,
    pub socket: PathBuf,
    pub audit: PathBuf,
    pub config: PathBuf,
    pub chrome_profile: PathBuf,
    pub extension: PathBuf,
}

impl Paths {
    pub fn discover() -> Result<Self> {
        #[cfg(feature = "testing")]
        let override_base = std::env::var_os("KEYFERRY_HOME").map(PathBuf::from);
        #[cfg(not(feature = "testing"))]
        let override_base: Option<PathBuf> = None;
        let base = match override_base {
            Some(path) => path,
            None => user()?.home.join("Library/Application Support/Keyferry"),
        };
        ensure!(base.is_absolute(), "Keyferry-Verzeichnis muss absolut sein");
        let socket = base.join("daemon.sock");
        let address: libc::sockaddr_un = unsafe { std::mem::zeroed() };
        ensure!(
            socket.as_os_str().as_bytes().len() < address.sun_path.len(),
            "Pfad für daemon.sock ist zu lang (maximal {} Bytes)",
            address.sun_path.len() - 1
        );
        Ok(Self {
            vault: base.join("vault.bin"),
            socket,
            audit: base.join("audit.jsonl"),
            config: base.join("config.json"),
            chrome_profile: base.join("chrome-profile"),
            extension: base.join("extension"),
            base,
        })
    }

    pub fn installed_binary(&self) -> PathBuf {
        self.base.join("bin/keyferry")
    }

    pub fn lock(&self) -> Result<File> {
        match DirBuilder::new().mode(0o700).create(&self.base) {
            Ok(()) => (),
            Err(error) if error.kind() == io::ErrorKind::AlreadyExists => (),
            Err(error) => {
                return Err(error).context("Keyferry-Verzeichnis konnte nicht erstellt werden");
            }
        }
        let metadata = fs::symlink_metadata(&self.base)?;
        ensure!(
            metadata.is_dir()
                && metadata.uid() == unsafe { libc::geteuid() }
                && metadata.mode() & 0o777 == 0o700,
            "Unsicheres Keyferry-Verzeichnis (erwartet: eigener Ordner mit Modus 0700)"
        );
        let file = OpenOptions::new()
            .write(true)
            .create(true)
            .truncate(false)
            .mode(0o600)
            .custom_flags(libc::O_NOFOLLOW | libc::O_CLOEXEC | libc::O_NONBLOCK)
            .open(self.base.join(OsStr::new("daemon.lock")))?;
        let metadata = file.metadata()?;
        ensure!(
            metadata.is_file()
                && metadata.uid() == unsafe { libc::geteuid() }
                && metadata.mode() & 0o777 == 0o600,
            "Unsichere Daemon-Sperrdatei"
        );
        ensure!(
            unsafe { libc::flock(file.as_raw_fd(), libc::LOCK_EX | libc::LOCK_NB) } == 0,
            "Daemon-Sperre konnte nicht belegt werden"
        );
        Ok(file)
    }
}
