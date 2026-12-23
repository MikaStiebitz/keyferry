//! Secrets as files, for programs that read a key only from a file. They lie on
//! a small drive in memory that exists as long as the command runs, so no value
//! is ever written to the disk.

use std::{
    ffi::{CStr, CString},
    fs::{self, DirBuilder, OpenOptions},
    io::Write,
    os::unix::{
        ffi::OsStrExt,
        fs::{DirBuilderExt, MetadataExt, OpenOptionsExt},
    },
    path::{Path, PathBuf},
    process::{Command, Stdio},
};

use anyhow::{Result, anyhow, ensure};

use crate::{keychain::random_id, paths::Paths};

const PREFIX: &str = "run-";
/// In blocks of 512 bytes. The smallest size that the file system accepts.
const BLOCKS: u32 = 1024;

pub struct MemoryDrive {
    folder: PathBuf,
}

impl MemoryDrive {
    pub fn new<'a>(
        paths: &Paths,
        files: impl Iterator<Item = (&'a str, &'a [u8])>,
    ) -> Result<Self> {
        // From here on, dropping it cleans up whatever exists already.
        let drive = Self {
            folder: paths.base.join(format!("{PREFIX}{}", random_id()?)),
        };
        DirBuilder::new().mode(0o700).create(&drive.folder)?;
        let failed = || anyhow!("Could not create a drive in memory for the key file");
        let attached = Command::new("/usr/bin/hdiutil")
            .args(["attach", "-nomount", &format!("ram://{BLOCKS}")])
            .stdin(Stdio::null())
            .output()?;
        let device = String::from_utf8_lossy(&attached.stdout).trim().to_owned();
        ensure!(
            attached.status.success() && device.starts_with("/dev/disk"),
            failed()
        );
        let owner = unsafe { libc::geteuid() }.to_string();
        let mounted = quiet(Command::new("/sbin/newfs_hfs").args(["-v", "keyferry", &device]))
            && quiet(
                Command::new("/sbin/mount_hfs")
                    .args(["-o", "nobrowse,nosuid,nodev,noexec"])
                    .args(["-u", &owner, "-m", "700", &device])
                    .arg(&drive.folder),
            );
        if !mounted {
            quiet(Command::new("/usr/bin/hdiutil").args(["detach", "-force", &device]));
            return Err(failed());
        }
        for (name, content) in files {
            OpenOptions::new()
                .write(true)
                .create_new(true)
                .mode(0o600)
                .open(drive.path(name))
                .and_then(|mut file| {
                    file.write_all(content)?;
                    // Some programs refuse a key without its last line break.
                    if content.contains(&b'\n') && !content.ends_with(b"\n") {
                        file.write_all(b"\n")?;
                    }
                    Ok(())
                })
                .map_err(|_| failed())?;
        }
        Ok(drive)
    }

    pub fn path(&self, name: &str) -> PathBuf {
        self.folder.join(name)
    }
}

impl Drop for MemoryDrive {
    fn drop(&mut self) {
        discard(&self.folder);
    }
}

/// Drives that a crash left behind.
pub fn clean(paths: &Paths) {
    for entry in fs::read_dir(&paths.base).into_iter().flatten().flatten() {
        if entry.file_name().to_string_lossy().starts_with(PREFIX) {
            discard(&entry.path());
        }
    }
}

fn discard(folder: &Path) {
    if let Some(device) = drive_at(folder) {
        quiet(Command::new("/sbin/umount").arg("-f").arg(folder));
        quiet(Command::new("/usr/bin/hdiutil").args(["detach", "-force", &device]));
    }
    // Removes only an empty folder, so nothing else can get lost here.
    let _ = fs::remove_dir(folder);
}

/// The device of the drive mounted at exactly this folder.
fn drive_at(folder: &Path) -> Option<String> {
    let (inside, outside) = (folder.metadata().ok()?, folder.parent()?.metadata().ok()?);
    if inside.dev() == outside.dev() {
        return None;
    }
    let path = CString::new(folder.as_os_str().as_bytes()).ok()?;
    let mut found = std::mem::MaybeUninit::<libc::statfs>::uninit();
    if unsafe { libc::statfs(path.as_ptr(), found.as_mut_ptr()) } != 0 {
        return None;
    }
    let found = unsafe { found.assume_init() };
    let device = unsafe { CStr::from_ptr(found.f_mntfromname.as_ptr()) };
    Some(device.to_str().ok()?.to_owned())
}

fn quiet(command: &mut Command) -> bool {
    command
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .status()
        .is_ok_and(|status| status.success())
}
