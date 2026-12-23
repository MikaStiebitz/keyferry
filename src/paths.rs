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
    path::{Path, PathBuf},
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
    ensure!(status == 0 && !found.is_null(), "User account not found");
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
    /// Where the Chrome of Keyferry puts downloads. The daemon empties it at once.
    pub incoming: PathBuf,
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
        ensure!(
            base.is_absolute(),
            "The Keyferry folder must be an absolute path"
        );
        let socket = base.join("daemon.sock");
        let address: libc::sockaddr_un = unsafe { std::mem::zeroed() };
        ensure!(
            socket.as_os_str().as_bytes().len() < address.sun_path.len(),
            "The path of daemon.sock is too long (at most {} bytes)",
            address.sun_path.len() - 1
        );
        Ok(Self {
            vault: base.join("vault.bin"),
            socket,
            audit: base.join("audit.log"),
            config: base.join("config.json"),
            chrome_profile: base.join("chrome-profile"),
            extension: base.join("extension"),
            incoming: base.join("incoming"),
            base,
        })
    }

    /// The home folder of the user, or a folder of its own in tests.
    pub fn home(&self) -> Result<PathBuf> {
        #[cfg(feature = "testing")]
        return Ok(self.base.join("home"));
        #[cfg(not(feature = "testing"))]
        Ok(user()?.home)
    }

    pub fn installed_binary(&self) -> PathBuf {
        self.base.join("bin/keyferry")
    }

    /// Never overwrites: a second file of the same name gets a number.
    pub fn move_to_downloads(&self, file: &Path) -> Result<()> {
        let folder = self.home()?.join("Downloads");
        fs::create_dir_all(&folder)?;
        let name = file.file_name().context("Invalid file name")?;
        let target = (0..1000)
            .map(|count| {
                let mut numbered = OsString::new();
                if count > 0 {
                    numbered.push(format!("{count} "));
                }
                numbered.push(name);
                folder.join(numbered)
            })
            .find(|target| target.symlink_metadata().is_err())
            .context("The Downloads folder is full of files with this name")?;
        fs::rename(file, target).context("Could not move a download")
    }

    pub fn lock(&self) -> Result<File> {
        match DirBuilder::new().mode(0o700).create(&self.base) {
            Ok(()) => (),
            Err(error) if error.kind() == io::ErrorKind::AlreadyExists => (),
            Err(error) => {
                return Err(error).context("Could not create the Keyferry folder");
            }
        }
        let metadata = fs::symlink_metadata(&self.base)?;
        ensure!(
            metadata.is_dir()
                && metadata.uid() == unsafe { libc::geteuid() }
                && metadata.mode() & 0o777 == 0o700,
            "The Keyferry folder is not safe (expected: your own folder with mode 0700)"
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
            "The daemon lock file is not safe"
        );
        ensure!(
            unsafe { libc::flock(file.as_raw_fd(), libc::LOCK_EX | libc::LOCK_NB) } == 0,
            "Could not take the daemon lock"
        );
        Ok(file)
    }
}
