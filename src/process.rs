use std::{
    ffi::CString,
    fs::File,
    io, mem,
    os::{
        fd::{AsRawFd, FromRawFd, RawFd},
        unix::{ffi::OsStrExt, process::ExitStatusExt},
    },
    path::Path,
    process::ExitStatus,
    ptr,
    sync::atomic::{AtomicBool, Ordering},
};

use anyhow::{Result, ensure};
use zeroize::Zeroizing;

static STOPPING: AtomicBool = AtomicBool::new(false);

extern "C" fn on_term(_: libc::c_int) {
    stop();
}

pub fn stop() {
    STOPPING.store(true, Ordering::Relaxed);
}

pub fn stopping() -> bool {
    STOPPING.load(Ordering::Relaxed)
}

pub fn harden() -> io::Result<()> {
    let limits = libc::rlimit {
        rlim_cur: 0,
        rlim_max: 0,
    };
    if unsafe { libc::setrlimit(libc::RLIMIT_CORE, &limits) } != 0 {
        return Err(io::Error::last_os_error());
    }
    unsafe {
        let mut action: libc::sigaction = mem::zeroed();
        action.sa_sigaction = on_term as *const () as usize;
        libc::sigemptyset(&mut action.sa_mask);
        if libc::sigaction(libc::SIGTERM, &action, ptr::null_mut()) != 0 {
            return Err(io::Error::last_os_error());
        }
    }
    Ok(())
}

pub fn pipe() -> io::Result<(File, File)> {
    let mut descriptors = [0; 2];
    if unsafe { libc::pipe(descriptors.as_mut_ptr()) } != 0 {
        return Err(io::Error::last_os_error());
    }
    let [read, write] = descriptors.map(|fd| unsafe { File::from_raw_fd(fd) });
    let protect = |file: File| {
        let fd = unsafe { libc::fcntl(file.as_raw_fd(), libc::F_DUPFD_CLOEXEC, 5) };
        if fd < 0 {
            return Err(io::Error::last_os_error());
        }
        Ok(unsafe { File::from_raw_fd(fd) })
    };
    Ok((protect(read)?, protect(write)?))
}

pub fn nonblocking(file: &File) -> io::Result<()> {
    let fd = file.as_raw_fd();
    let flags = unsafe { libc::fcntl(fd, libc::F_GETFL) };
    if flags < 0 || unsafe { libc::fcntl(fd, libc::F_SETFL, flags | libc::O_NONBLOCK) } < 0 {
        return Err(io::Error::last_os_error());
    }
    Ok(())
}

pub fn poll(fd: RawFd, event: libc::c_short, timeout_ms: i32) -> io::Result<()> {
    let mut poll_fd = libc::pollfd {
        fd,
        events: event,
        revents: 0,
    };
    let status = unsafe { libc::poll(&mut poll_fd, 1, timeout_ms) };
    if status < 0 {
        let error = io::Error::last_os_error();
        if error.kind() != io::ErrorKind::Interrupted {
            return Err(error);
        }
    }
    Ok(())
}

fn check(status: libc::c_int) -> io::Result<()> {
    if status == 0 {
        Ok(())
    } else {
        Err(io::Error::from_raw_os_error(status))
    }
}

struct Actions(libc::posix_spawn_file_actions_t);

impl Drop for Actions {
    fn drop(&mut self) {
        unsafe { libc::posix_spawn_file_actions_destroy(&mut self.0) };
    }
}

struct Attributes(libc::posix_spawnattr_t);

impl Drop for Attributes {
    fn drop(&mut self) {
        unsafe { libc::posix_spawnattr_destroy(&mut self.0) };
    }
}

pub struct Spawn<'a> {
    pub program: &'a Path,
    pub argv: &'a [CString],
    pub cwd: Option<&'a Path>,
    pub env: &'a [Zeroizing<Vec<u8>>],
    pub descriptors: &'a [(RawFd, RawFd)],
}

pub fn environment(name: &[u8], value: &[u8]) -> Result<Zeroizing<Vec<u8>>> {
    ensure!(
        !name.contains(&0) && !value.contains(&0),
        "Invalid process environment"
    );
    let mut entry = Zeroizing::new(Vec::with_capacity(name.len() + value.len() + 2));
    entry.extend_from_slice(name);
    entry.push(b'=');
    entry.extend_from_slice(value);
    entry.push(0);
    Ok(entry)
}

impl Spawn<'_> {
    pub fn start(self, verify: impl FnOnce() -> Result<()>) -> Result<Child> {
        let program = CString::new(self.program.as_os_str().as_bytes())?;
        let argv = self
            .argv
            .iter()
            .map(|arg| arg.as_ptr().cast_mut())
            .chain([ptr::null_mut()])
            .collect::<Vec<_>>();
        let env = self
            .env
            .iter()
            .map(|entry| entry.as_ptr().cast_mut().cast())
            .chain([ptr::null_mut()])
            .collect::<Vec<_>>();
        let mut actions = ptr::null_mut();
        check(unsafe { libc::posix_spawn_file_actions_init(&mut actions) })?;
        let mut actions = Actions(actions);
        if let Some(cwd) = self.cwd {
            let cwd = CString::new(cwd.as_os_str().as_bytes())?;
            check(unsafe {
                // The variant without `_np` needs macOS 26.
                libc::posix_spawn_file_actions_addchdir_np(&mut actions.0, cwd.as_ptr())
            })?;
        }
        for fd in 0..=2 {
            if !self
                .descriptors
                .iter()
                .any(|&(_, destination)| destination == fd)
            {
                let mode = if fd == 0 {
                    libc::O_RDONLY
                } else {
                    libc::O_WRONLY
                };
                check(unsafe {
                    libc::posix_spawn_file_actions_addopen(
                        &mut actions.0,
                        fd,
                        c"/dev/null".as_ptr(),
                        mode,
                        0,
                    )
                })?;
            }
        }
        for &(from, to) in self.descriptors {
            check(unsafe { libc::posix_spawn_file_actions_adddup2(&mut actions.0, from, to) })?;
        }
        let mut attributes = ptr::null_mut();
        check(unsafe { libc::posix_spawnattr_init(&mut attributes) })?;
        let mut attributes = Attributes(attributes);
        let mut signals = 0;
        unsafe {
            libc::sigemptyset(&mut signals);
            libc::sigaddset(&mut signals, libc::SIGPIPE);
            libc::sigaddset(&mut signals, libc::SIGTERM);
            check(libc::posix_spawnattr_setsigdefault(
                &mut attributes.0,
                &signals,
            ))?;
            check(libc::posix_spawnattr_setpgroup(&mut attributes.0, 0))?;
            check(libc::posix_spawnattr_setflags(
                &mut attributes.0,
                (libc::POSIX_SPAWN_CLOEXEC_DEFAULT
                    | libc::POSIX_SPAWN_SETPGROUP
                    | libc::POSIX_SPAWN_SETSIGDEF) as libc::c_short,
            ))?;
        }
        verify()?;
        ensure!(!stopping(), "The daemon is shutting down");
        let mut pid = 0;
        check(unsafe {
            libc::posix_spawn(
                &mut pid,
                program.as_ptr(),
                &actions.0,
                &attributes.0,
                argv.as_ptr(),
                env.as_ptr(),
            )
        })?;
        Ok(Child { pid: Some(pid) })
    }
}

pub struct Child {
    pid: Option<libc::pid_t>,
}

impl Child {
    pub fn pid(&self) -> libc::pid_t {
        self.pid.expect("child must be unreaped")
    }

    pub fn exited(&self) -> io::Result<bool> {
        let pid = self.pid();
        let mut information: libc::siginfo_t = unsafe { mem::zeroed() };
        loop {
            let status = unsafe {
                libc::waitid(
                    libc::P_PID,
                    pid as libc::id_t,
                    &mut information,
                    libc::WEXITED | libc::WNOHANG | libc::WNOWAIT,
                )
            };
            if status == 0 {
                return Ok(unsafe { information.si_pid() } == pid);
            }
            let error = io::Error::last_os_error();
            if error.kind() != io::ErrorKind::Interrupted {
                return Err(error);
            }
        }
    }

    pub fn kill_and_reap(&mut self) -> io::Result<ExitStatus> {
        let pid = self.pid();
        // Keep the group leader unreaped until after the group signal, preventing PID reuse.
        let signal = unsafe { libc::kill(-pid, libc::SIGKILL) };
        let signal_error = (signal != 0).then(io::Error::last_os_error);
        if let Some(error) = signal_error
            && error.raw_os_error() != Some(libc::ESRCH)
            // macOS also reports EPERM when only the exited leader is left.
            && !(error.raw_os_error() == Some(libc::EPERM) && self.exited()?)
        {
            return Err(error);
        }
        let mut status = 0;
        loop {
            let waited = unsafe { libc::waitpid(pid, &mut status, 0) };
            if waited == pid {
                self.pid = None;
                return Ok(ExitStatus::from_raw(status));
            }
            let error = io::Error::last_os_error();
            if error.kind() != io::ErrorKind::Interrupted {
                self.pid = None;
                return Err(error);
            }
        }
    }
}

impl Drop for Child {
    fn drop(&mut self) {
        if self.pid.is_some() {
            let _ = self.kill_and_reap();
        }
    }
}

pub fn c_string(input: &str) -> Result<CString> {
    CString::new(input).map_err(|_| anyhow::anyhow!("The command contains a NUL character"))
}
pub fn exists(pid: libc::pid_t) -> bool {
    unsafe { libc::kill(pid, 0) == 0 }
}

/// Whether the other side of a socket has closed it.
pub fn hung_up(fd: libc::c_int) -> bool {
    let mut byte = 0_u8;
    let flags = libc::MSG_PEEK | libc::MSG_DONTWAIT;
    unsafe { libc::recv(fd, ptr::from_mut(&mut byte).cast(), 1, flags) == 0 }
}
