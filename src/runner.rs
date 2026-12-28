use std::{
    collections::HashMap,
    ffi::{CString, OsStr},
    fs::{self, File, OpenOptions},
    io::{self, Read},
    os::{
        fd::AsRawFd,
        unix::{
            ffi::OsStrExt,
            fs::{MetadataExt, OpenOptionsExt},
        },
    },
    path::{Path, PathBuf},
    sync::{
        Arc, LazyLock, Mutex,
        atomic::{AtomicBool, Ordering},
    },
    thread,
    time::{Duration, Instant},
};

use anyhow::{Result, anyhow, ensure};
use regex::Regex;
use serde::Deserialize;
use sha2::{Digest, Sha256};
use time::OffsetDateTime;

use crate::{
    approval::{Question, quote},
    memory::MemoryDrive,
    paths::{Paths, user},
    process::{self, Child, Spawn, c_string, environment},
    protocol::{RunOutput, RunRequest},
    redact::{Captured, Redactor},
    vault::{Approval, Environment, Secret, Vault},
    window::{Content, Item},
};

const DEFAULT_PATH: &str = "/opt/homebrew/bin:/usr/local/bin:/usr/bin:/bin:/usr/sbin:/sbin";
static ENV_NAME: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"\A[A-Z_][A-Z0-9_]*\z").unwrap());

#[derive(Deserialize)]
struct Config {
    path: String,
}

pub type Selection = Vec<(String, Arc<Secret>)>;

pub struct Prepared {
    pub request: RunRequest,
    pub program: PathBuf,
    pub cwd: PathBuf,
    argv: Vec<CString>,
    hash: [u8; 32],
    search_path: String,
}

impl Prepared {
    pub fn new(mut request: RunRequest, paths: &Paths) -> Result<Self> {
        ensure!(
            !request.argv.is_empty() && !request.argv[0].is_empty(),
            "The command is missing"
        );
        if let Some(store) = &mut request.store {
            store.check()?;
        }
        ensure!(
            !request.env.is_empty() || request.store.is_some(),
            "At least one secret is required"
        );
        ensure!(
            (1..=600).contains(&request.timeout_secs),
            "The timeout must be between 1 and 600 seconds"
        );
        ensure!(
            request.env.keys().all(|name| allowed_env(name)),
            "This environment variable name is not allowed"
        );
        ensure!(
            request
                .env
                .values()
                .all(|name| crate::github::valid_name(name)),
            "Invalid secret reference"
        );
        ensure!(
            request
                .as_files
                .iter()
                .all(|name| request.env.contains_key(name)),
            "as_files may only name variables from env"
        );
        let search_path = match fs::read(&paths.config) {
            Ok(bytes) => {
                serde_json::from_slice::<Config>(&bytes)
                    .map_err(|_| anyhow!("Invalid config.json"))?
                    .path
            }
            Err(error) if error.kind() == io::ErrorKind::NotFound => DEFAULT_PATH.into(),
            Err(_) => return Err(anyhow!("Could not read config.json")),
        };
        ensure!(
            std::env::split_paths(&search_path).all(|entry| entry.is_absolute()),
            "PATH may only contain absolute folders"
        );
        let program = resolve(&request.argv[0], &search_path)?;
        let cwd = fs::canonicalize(&request.cwd)
            .map_err(|_| anyhow!("Could not resolve the working directory"))?;
        ensure!(
            program.to_str().is_some() && cwd.to_str().is_some(),
            "The program path and the working directory must be UTF-8"
        );
        ensure!(cwd.is_dir(), "The working directory is not a directory");
        let argv = request
            .argv
            .iter()
            .map(|arg| c_string(arg))
            .collect::<Result<Vec<_>>>()?;
        let hash = file_hash(&program)?;
        Ok(Self {
            request,
            program,
            cwd,
            argv,
            hash,
            search_path,
        })
    }

    pub fn select(&self, vault: &Vault) -> Result<Selection> {
        vault.ensure_available()?;
        let now = OffsetDateTime::now_utc();
        self.request
            .env
            .iter()
            .map(|(variable, name)| {
                let found = vault
                    .secrets()
                    .iter()
                    .find(|secret| {
                        secret.metadata.name == *name
                            && secret.metadata.expires_at.is_none_or(|expiry| expiry > now)
                    })
                    .ok_or_else(|| anyhow!("Unknown or expired secret “{name}”"))?;
                Ok((variable.clone(), Arc::clone(found)))
            })
            .collect()
    }

    pub fn approval(&self, selected: &Selection) -> Approval {
        // No variable has a space in its name, so this cannot be mistaken for another one.
        let keys = selected.iter().map(|(key, _)| match self.is_file(key) {
            true => format!("{key} file"),
            false => key.clone(),
        });
        let keys = keys.collect::<Vec<_>>();
        let pairs = keys
            .iter()
            .zip(selected)
            .map(|(key, (_, secret))| (key.as_str(), secret.metadata.id.as_str()))
            .collect::<Vec<_>>();
        Approval {
            key: approval_key(
                &pairs,
                &self.program,
                &self.hash,
                &self.request.argv,
                &self.cwd,
            ),
            argv: self.request.argv.iter().map(|arg| quote(arg)).collect(),
            cwd: self.cwd.to_string_lossy().into_owned(),
            secret_ids: pairs.iter().map(|(_, id)| (*id).into()).collect(),
            created_at: crate::vault::now(),
        }
    }

    pub fn question(&self, selected: &Selection, approval: &Approval) -> Question {
        let bindings = selected
            .iter()
            .map(|(variable, secret)| {
                let place = secret
                    .metadata
                    .environment
                    .map_or(String::new(), |place| format!("{}, ", place.label()));
                let kind = if self.is_file(variable) { "file " } else { "" };
                format!("“{}” ({place}as {kind}{variable})", secret.metadata.name)
            })
            .collect::<Vec<_>>()
            .join(", ");
        let program = quote(&self.program.to_string_lossy());
        let folder = quote(&approval.cwd);
        let command = approval.argv.join(" ");
        let kept = self.request.store.as_ref().map(|store| {
            let names = store.secrets.keys().map(|name| format!("“{name}”"));
            names.collect::<Vec<_>>().join(", ")
        });
        let mut effect = match selected.len() {
            0 => String::new(),
            1 => format!("use the secret {bindings}"),
            _ => format!("use the secrets {bindings}"),
        };
        if let Some(names) = &kept {
            let and = if effect.is_empty() { "" } else { " and " };
            effect += &format!("{and}save its output as {names}, only this time");
        } else {
            effect += " from now on";
        }

        let tool = self.program.file_name().unwrap_or_default();
        let tool = quote(&tool.to_string_lossy());
        let short = match selected.as_slice() {
            [] => format!("let {tool} create a new secret"),
            [(_, secret)] => format!("let {tool} use “{}”", secret.metadata.name),
            all => format!("let {tool} use {} secrets", all.len()),
        };
        let items = selected.iter().map(|(variable, secret)| Item {
            name: secret.metadata.name.clone(),
            detail: if self.is_file(variable) {
                format!("As a file, its path in {variable}")
            } else {
                format!("As {variable}")
            },
            badge: secret
                .metadata
                .environment
                .map(|place| (place.label().into(), place == Environment::Production)),
        });
        Question {
            reason: format!(
                "let this command {effect}: {command}  –  Program: {program}  –  Folder: {folder}"
            ),
            short,
            content: Content {
                title: match selected.len() {
                    0 => format!("Let {tool} create a secret?"),
                    1 => format!("Let {tool} use this key?"),
                    count => format!("Let {tool} use these {count} keys?"),
                },
                text: format!(
                    "Your agent wants to run a command. It does not see the {}.",
                    if selected.len() > 1 { "values" } else { "value" }
                ),
                items: items.collect(),
                command: Some(command),
                place: vec![format!("Program: {program}"), format!("Folder: {folder}")],
                note: match kept {
                    Some(names) => {
                        format!("Its output is saved as {names}. This applies only once.")
                    }
                    None => "From now on without asking, but only exactly this command in this folder. You can take that back in the Keyferry app.".into(),
                },
                ..Content::default()
            },
        }
    }

    pub fn argv_hash(&self) -> String {
        let mut hash = Sha256::new();
        hash_argv(&mut hash, &self.request.argv);
        hex::encode(hash.finalize())
    }

    pub fn is_file(&self, variable: &str) -> bool {
        self.request.as_files.contains(variable)
    }

    pub fn start(&self, selected: &Selection, drive: Option<MemoryDrive>) -> Result<Running> {
        let account = user()?;
        let temporary = std::env::temp_dir();
        let mut env = [
            ("PATH", OsStr::new(&self.search_path)),
            ("HOME", account.home.as_os_str()),
            ("USER", &account.name),
            ("LOGNAME", &account.name),
            ("TMPDIR", temporary.as_os_str()),
            ("LANG", OsStr::new("en_US.UTF-8")),
            ("NO_COLOR", OsStr::new("1")),
        ]
        .into_iter()
        .map(|(key, value)| environment(key.as_bytes(), value.as_bytes()))
        .collect::<Result<Vec<_>>>()?;
        for (variable, secret) in selected {
            let file = drive.as_ref().filter(|_| self.is_file(variable));
            let path = file.map(|drive| drive.path(variable));
            let value = match &path {
                Some(path) => path.as_os_str().as_bytes(),
                None => secret.value.expose().as_bytes(),
            };
            env.push(environment(variable.as_bytes(), value)?);
        }
        let (stdout, out_write) = process::pipe()?;
        let (stderr, err_write) = process::pipe()?;
        process::nonblocking(&stdout)?;
        process::nonblocking(&stderr)?;
        let child = Spawn {
            program: &self.program,
            argv: &self.argv,
            cwd: Some(&self.cwd),
            env: &env,
            descriptors: &[(out_write.as_raw_fd(), 1), (err_write.as_raw_fd(), 2)],
        }
        .start(|| {
            ensure!(
                file_hash(&self.program)? == self.hash,
                "The program has changed since it was approved"
            );
            Ok(())
        })?;
        Ok(Running {
            child,
            stdout,
            stderr,
            deadline: Instant::now() + Duration::from_secs(self.request.timeout_secs),
            _drive: drive,
        })
    }
}

pub fn allowed_env(name: &str) -> bool {
    ENV_NAME.is_match(name)
        && !matches!(
            name,
            "PATH"
                | "HOME"
                | "SHELL"
                | "IFS"
                | "ENV"
                | "BASH_ENV"
                | "NODE_OPTIONS"
                | "PYTHONSTARTUP"
                | "PYTHONPATH"
                | "PERL5OPT"
                | "RUBYOPT"
        )
        && !["DYLD_", "LD_", "GIT_"]
            .iter()
            .any(|prefix| name.starts_with(prefix))
}

fn resolve(name: &str, path: &str) -> Result<PathBuf> {
    let valid = |path: &Path| {
        let canonical = fs::canonicalize(path).ok()?;
        let metadata = canonical.metadata().ok()?;
        if metadata.is_file() && metadata.mode() & 0o111 != 0 {
            let path = CString::new(canonical.as_os_str().as_bytes()).ok()?;
            if unsafe { libc::access(path.as_ptr(), libc::X_OK) } == 0 {
                return Some(canonical);
            }
        }
        None
    };
    let path_name = Path::new(name);
    if path_name.is_absolute() {
        return valid(path_name).ok_or_else(|| anyhow!("The program is not executable"));
    }
    ensure!(
        !name.contains('/') && !matches!(name, "." | ".."),
        "Relative program paths are not allowed"
    );
    std::env::split_paths(path)
        .find_map(|dir| valid(&dir.join(name)))
        .ok_or_else(|| anyhow!("The program was not found in PATH"))
}

fn file_hash(path: &Path) -> Result<[u8; 32]> {
    type Known = HashMap<PathBuf, (Stamp, [u8; 32])>;
    static KNOWN: LazyLock<Mutex<Known>> = LazyLock::new(Default::default);
    let error = || anyhow!("Could not check the program");
    let mut file = OpenOptions::new()
        .read(true)
        .custom_flags(libc::O_NONBLOCK | libc::O_NOFOLLOW)
        .open(path)
        .map_err(|_| error())?;
    let metadata = file.metadata().map_err(|_| error())?;
    ensure!(metadata.is_file(), "The program is not a regular file");
    let stamp = stamp(&metadata);
    if let Some((known, hash)) = KNOWN.lock().unwrap().get(path)
        && *known == stamp
    {
        return Ok(*hash);
    }
    let mut hash = Sha256::new();
    let mut buffer = vec![0; 1024 * 1024];
    loop {
        let read = file.read(&mut buffer).map_err(|_| error())?;
        if read == 0 {
            break;
        }
        hash.update(&buffer[..read]);
    }
    let hash = hash.finalize().into();
    let after = file.metadata().map_err(|_| error())?;
    ensure!(
        self::stamp(&after) == stamp,
        "The program changed while it was being checked"
    );
    KNOWN.lock().unwrap().insert(path.to_owned(), (stamp, hash));
    Ok(hash)
}

/// Device, inode, size, and change time. The system sets the change time on
/// every write, and a program cannot set it back.
type Stamp = (u64, u64, u64, i64, i64);

fn stamp(metadata: &fs::Metadata) -> Stamp {
    (
        metadata.dev(),
        metadata.ino(),
        metadata.size(),
        metadata.ctime(),
        metadata.ctime_nsec(),
    )
}

fn field(hash: &mut Sha256, bytes: &[u8]) {
    hash.update((bytes.len() as u64).to_be_bytes());
    hash.update(bytes);
}

fn hash_argv(hash: &mut Sha256, argv: &[String]) {
    hash.update((argv.len() as u64).to_be_bytes());
    for argument in argv {
        field(hash, argument.as_bytes());
    }
}

fn approval_key(
    pairs: &[(&str, &str)],
    program: &Path,
    binary: &[u8; 32],
    argv: &[String],
    cwd: &Path,
) -> String {
    let mut pairs = pairs.to_vec();
    pairs.sort_unstable();
    let mut hash = Sha256::new();
    hash.update((pairs.len() as u64).to_be_bytes());
    for (variable, id) in pairs {
        field(&mut hash, variable.as_bytes());
        field(&mut hash, id.as_bytes());
    }
    field(&mut hash, program.as_os_str().as_bytes());
    field(&mut hash, binary);
    hash_argv(&mut hash, argv);
    field(&mut hash, cwd.as_os_str().as_bytes());
    hex::encode(hash.finalize())
}

struct Drain<'a>(File, &'a AtomicBool, usize);

impl Read for Drain<'_> {
    fn read(&mut self, bytes: &mut [u8]) -> io::Result<usize> {
        loop {
            let finishing = self.1.load(Ordering::Acquire);
            let limit = if finishing {
                bytes.len().min(self.2)
            } else {
                bytes.len()
            };
            match self.0.read(&mut bytes[..limit]) {
                Ok(read) => {
                    if finishing {
                        self.2 -= read;
                    }
                    return Ok(read);
                }
                Err(error) if error.kind() == io::ErrorKind::WouldBlock => {
                    if self.1.load(Ordering::Acquire) {
                        return Ok(0);
                    }
                    process::poll(self.0.as_raw_fd(), libc::POLLIN, 25)?;
                }
                Err(error) if error.kind() == io::ErrorKind::Interrupted => continue,
                result => return result,
            }
        }
    }
}

pub struct Running {
    child: Child,
    stdout: File,
    stderr: File,
    deadline: Instant,
    /// Goes away with its files when the command has ended.
    _drive: Option<MemoryDrive>,
}

/// The output as it came. Only `redacted` makes it fit for others.
pub struct Finished {
    pub stdout: Captured,
    pub stderr: Captured,
    pub exit_code: Option<i32>,
    pub timed_out: bool,
}

impl Finished {
    pub fn redacted(&self, redactor: &Redactor) -> RunOutput {
        let (stdout, out_cut) = redactor.finish(&self.stdout);
        let (stderr, err_cut) = redactor.finish(&self.stderr);
        RunOutput {
            stdout,
            stderr,
            exit_code: self.exit_code,
            timed_out: self.timed_out,
            truncated: out_cut || err_cut,
            kept: None,
        }
    }
}

impl Running {
    pub fn finish(mut self) -> Result<Finished> {
        let finished = AtomicBool::new(false);
        let started = Instant::now();
        thread::scope(|scope| {
            let out =
                scope.spawn(|| Captured::read(Drain(self.stdout, &finished, 2 * 1024 * 1024)));
            let err =
                scope.spawn(|| Captured::read(Drain(self.stderr, &finished, 2 * 1024 * 1024)));
            let wait = (|| -> Result<_> {
                let timed_out = loop {
                    if self.child.exited()? {
                        break false;
                    }
                    if Instant::now() >= self.deadline || process::stopping() {
                        break true;
                    }
                    // Quick commands should not wait for the next look.
                    let waited = started.elapsed() / 20;
                    thread::sleep(
                        waited.clamp(Duration::from_millis(1), Duration::from_millis(10)),
                    );
                };
                Ok((self.child.kill_and_reap()?.code(), timed_out))
            })();
            finished.store(true, Ordering::Release);
            let error = || anyhow!("Could not read the command output");
            let stdout = out.join().map_err(|_| error())?.map_err(|_| error())?;
            let stderr = err.join().map_err(|_| error())?.map_err(|_| error())?;
            let (exit_code, timed_out) = wait?;
            Ok(Finished {
                stdout,
                stderr,
                exit_code,
                timed_out,
            })
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn changed_program_gets_a_new_hash() {
        let directory = tempfile::tempdir().unwrap();
        let path = directory.path().join("program");
        fs::write(&path, b"one").unwrap();
        let first = file_hash(&path).unwrap();
        assert_eq!(file_hash(&path).unwrap(), first);
        fs::write(&path, b"two").unwrap();
        assert_ne!(file_hash(&path).unwrap(), first);
    }

    #[test]
    fn approval_key_covers_every_input() {
        let p = Path::new("/bin/program");
        let d = Path::new("/cwd");
        let argv = ["a b".into()];
        let hash = [2; 32];
        let pairs = [("TOKEN", "id")];
        let key = approval_key(&pairs, p, &hash, &argv, d);
        for changed in [
            approval_key(&[("TOKEN2", "id")], p, &hash, &argv, d),
            approval_key(&[("TOKEN", "other")], p, &hash, &argv, d),
            approval_key(&pairs, Path::new("/other"), &hash, &argv, d),
            approval_key(&pairs, p, &[3; 32], &argv, d),
            approval_key(&pairs, p, &hash, &["a".into(), "b".into()], d),
            approval_key(&pairs, p, &hash, &argv, Path::new("/other")),
        ] {
            assert_ne!(key, changed);
        }
    }

    #[test]
    fn directly_spawned_process_redacts_and_kills_its_group() {
        let directory = tempfile::tempdir().unwrap();
        let base = directory.path();
        let paths = Paths {
            base: base.to_owned(),
            vault: base.join("vault.bin"),
            socket: base.join("daemon.sock"),
            audit: base.join("audit.log"),
            config: base.join("config.json"),
            chrome_profile: base.join("chrome-profile"),
            extension: base.join("extension"),
            incoming: base.join("incoming"),
        };
        let request = RunRequest {
            argv: vec![
                "/bin/sh".into(),
                "-c".into(),
                "printf '%s\\n' \"$T\"; /bin/sleep 20 & echo $!; wait".into(),
            ],
            cwd: base.to_str().unwrap().into(),
            env: [("T".into(), "test".into())].into(),
            as_files: Default::default(),
            timeout_secs: 1,
            store: None,
        };
        let mut vault = Vault::open(paths.vault.clone(), zeroize::Zeroizing::new([2; 32])).unwrap();
        let now = OffsetDateTime::now_utc();
        vault
            .insert(Secret {
                metadata: crate::vault::SecretMetadata {
                    id: "fixture".into(),
                    name: "test".into(),
                    provider: "github".into(),
                    created_at: now,
                    expires_at: Some(now + time::Duration::days(1)),
                    requested_permissions: Default::default(),
                    resource_owner: None,
                    note: None,
                    project: None,
                    environment: None,
                    source: None,
                },
                value: serde_json::from_str(r#""fixture-secret""#).unwrap(),
            })
            .unwrap();
        let prepared = Prepared::new(request, &paths).unwrap();
        let selected = prepared.select(&vault).unwrap();
        let result = prepared
            .start(&selected, None)
            .unwrap()
            .finish()
            .unwrap()
            .redacted(&Redactor::new(vault.secrets()).unwrap());
        assert!(result.timed_out);
        let mut lines = result.stdout.lines();
        assert_eq!(lines.next(), Some("[keyferry:test]"));
        let pid = lines.next().unwrap().parse::<libc::pid_t>().unwrap();
        let deadline = Instant::now() + Duration::from_secs(2);
        loop {
            let mut info = std::mem::MaybeUninit::<libc::proc_bsdinfo>::uninit();
            let size = std::mem::size_of::<libc::proc_bsdinfo>() as i32;
            let read = unsafe {
                libc::proc_pidinfo(
                    pid,
                    libc::PROC_PIDTBSDINFO,
                    0,
                    info.as_mut_ptr().cast(),
                    size,
                )
            };
            if read != size || unsafe { info.assume_init() }.pbi_status == libc::SZOMB {
                break;
            }
            assert!(Instant::now() < deadline, "grandchild still running");
            thread::sleep(Duration::from_millis(10));
        }
    }

    #[test]
    fn environment_names_are_restricted() {
        for name in [
            "PATH",
            "DYLD_INSERT_LIBRARIES",
            "LD_PRELOAD",
            "GIT_CONFIG",
            "NODE_OPTIONS",
            "TOKEN-X",
            "t",
            "1T",
        ] {
            assert!(!allowed_env(name));
        }
        assert!(allowed_env("GH_TOKEN"));
    }
}
