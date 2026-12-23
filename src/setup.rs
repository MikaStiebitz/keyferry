//! Installation, removal and self-check for the current user.

use std::{
    ffi::OsStr,
    fs::{self, DirBuilder, OpenOptions},
    io::{self, Read, Write},
    os::unix::fs::{DirBuilderExt, OpenOptionsExt, symlink},
    path::{Path, PathBuf},
    process::{Command, Stdio},
    sync::{LazyLock, mpsc},
    thread,
    time::{Duration, Instant},
};

use anyhow::{Context, Result, anyhow, bail, ensure};
use serde_json::json;

use crate::{
    approval::{ApprovalResult, make_approver, quote},
    chrome, client, keychain,
    native_host::{EXTENSION_ID, origin},
    paths::Paths,
    peer,
};

const LABEL: &str = "dev.keyferry.daemon";
const HOST: &str = "dev.keyferry.host";

/// Everything outside the base directory.
struct Home {
    agent: PathBuf,
    app: PathBuf,
    link: PathBuf,
    claude_skill: PathBuf,
    codex_skill: PathBuf,
}

impl Home {
    fn new(_paths: &Paths) -> Result<Self> {
        #[cfg(feature = "testing")]
        let home = _paths.base.join("home");
        #[cfg(not(feature = "testing"))]
        let home = crate::paths::user()?.home;
        Ok(Self {
            agent: home.join(format!("Library/LaunchAgents/{LABEL}.plist")),
            app: home.join("Applications/Keyferry.app"),
            link: home.join(".local/bin/keyferry"),
            claude_skill: home.join(".claude/skills/keyferry"),
            codex_skill: home.join(".codex/skills/keyferry"),
        })
    }
}

fn host_manifest(paths: &Paths) -> PathBuf {
    paths
        .chrome_profile
        .join(format!("NativeMessagingHosts/{HOST}.json"))
}

fn private_dir(path: &Path) -> Result<()> {
    DirBuilder::new()
        .recursive(true)
        .mode(0o700)
        .create(path)
        .with_context(|| format!("Could not create the folder: {}", path.display()))
}

/// Replaces a file in one step. A running program keeps its old copy.
fn write(path: &Path, content: &[u8], mode: u32) -> Result<()> {
    let folder = path.parent().ok_or_else(|| anyhow!("Invalid path"))?;
    private_dir(folder)?;
    let temporary = folder.join(format!(".keyferry-{}", keychain::random_id()?));
    let result = OpenOptions::new()
        .write(true)
        .create_new(true)
        .mode(mode)
        .open(&temporary)
        .and_then(|mut file| file.write_all(content))
        .and_then(|()| fs::rename(&temporary, path));
    if result.is_err() {
        let _ = fs::remove_file(&temporary);
    }
    result.with_context(|| format!("Could not write the file: {}", path.display()))
}

/// Removes a file, link or folder without following links. Missing is fine.
fn remove(path: &Path) -> Result<()> {
    let attempt = || match path.symlink_metadata() {
        Ok(found) if found.is_dir() => fs::remove_dir_all(path),
        Ok(_) => fs::remove_file(path),
        Err(error) => Err(error),
    };
    let mut result = attempt();
    // Chrome may still write to its profile while it shuts down.
    for _ in 0..20 {
        if !matches!(&result, Err(error) if error.kind() == io::ErrorKind::DirectoryNotEmpty) {
            break;
        }
        thread::sleep(Duration::from_millis(100));
        result = attempt();
    }
    match result {
        Err(error) if error.kind() != io::ErrorKind::NotFound => {
            Err(error).with_context(|| format!("Could not remove: {}", path.display()))
        }
        _ => Ok(()),
    }
}

/// `ditto` keeps the signature of an app bundle intact.
fn replace_folder(from: &Path, to: &Path) -> Result<()> {
    let folder = to.parent().ok_or_else(|| anyhow!("Invalid path"))?;
    private_dir(folder)?;
    let temporary = folder.join(format!(".keyferry-{}", keychain::random_id()?));
    let copied = quiet(
        Command::new("/usr/bin/ditto")
            .arg("--noqtn")
            .arg(from)
            .arg(&temporary),
    );
    if !copied {
        let _ = remove(&temporary);
        bail!("Could not copy: {}", from.display());
    }
    remove(to)?;
    fs::rename(&temporary, to)?;
    Ok(())
}

fn quiet(command: &mut Command) -> bool {
    command
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .status()
        .is_ok_and(|status| status.success())
}

fn signed_by_developer(path: &Path) -> bool {
    quiet(
        Command::new("/usr/bin/codesign")
            .args(["--verify", "--strict", "-R=anchor apple generic"])
            .arg(path),
    )
}

/// The app whose `Contents/Resources/Setup` this folder is.
fn app_around(folder: &Path) -> Result<Option<PathBuf>> {
    let folder = folder.canonicalize()?;
    Ok(folder
        .ends_with("Contents/Resources/Setup")
        .then(|| folder.ancestors().nth(3).map(Path::to_owned))
        .flatten())
}

static LOGIN_PATH: LazyLock<Option<String>> = LazyLock::new(login_path);

/// PATH of the user's login shell, because launchd starts us without it.
fn login_path() -> Option<String> {
    const MARK: &str = "__keyferry__";
    let shell = std::env::var_os("SHELL").unwrap_or_else(|| "/bin/zsh".into());
    let mut child = Command::new(shell)
        .args(["-ilc", &format!("printf '{MARK}%s{MARK}' \"$PATH\"")])
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .spawn()
        .ok()?;
    // Programs started by the shell's profile may keep the pipe open, so read
    // only up to the second mark and never wait for the end.
    let mut stdout = child.stdout.take()?;
    let (send, receive) = mpsc::channel();
    thread::spawn(move || {
        let mut output = Vec::new();
        let mut chunk = [0; 4096];
        while let Ok(count @ 1..) = stdout.read(&mut chunk) {
            output.extend_from_slice(&chunk[..count]);
            let text = String::from_utf8_lossy(&output);
            if let [_, path, _, ..] = text.split(MARK).collect::<Vec<_>>()[..] {
                let _ = send.send(path.to_owned());
                return;
            }
        }
    });
    let path = receive.recv_timeout(Duration::from_secs(5)).ok();
    let _ = child.kill();
    let _ = child.wait();
    let path = path?;
    let mut seen = Vec::new();
    for entry in path.split(':').filter(|entry| entry.starts_with('/')) {
        if !seen.contains(&entry) {
            seen.push(entry);
        }
    }
    (!seen.is_empty()).then(|| seen.join(":"))
}

fn xml(text: &str) -> String {
    text.replace('&', "&amp;")
        .replace('<', "&lt;")
        .replace('>', "&gt;")
}

fn launch_agent(paths: &Paths) -> String {
    let binary = xml(&paths.installed_binary().to_string_lossy());
    let log = xml(&paths.base.join("daemon.log").to_string_lossy());
    format!(
        r#"<?xml version="1.0" encoding="UTF-8"?>
<!DOCTYPE plist PUBLIC "-//Apple//DTD PLIST 1.0//EN" "http://www.apple.com/DTDs/PropertyList-1.0.dtd">
<plist version="1.0">
<dict>
  <key>Label</key><string>{LABEL}</string>
  <key>ProgramArguments</key><array><string>{binary}</string><string>daemon</string></array>
  <key>RunAtLoad</key><true/>
  <key>KeepAlive</key><dict><key>SuccessfulExit</key><false/></dict>
  <key>LimitLoadToSessionType</key><string>Aqua</string>
  <key>ProcessType</key><string>Interactive</string>
  <key>StandardErrorPath</key><string>{log}</string>
</dict>
</plist>
"#
    )
}

fn domain() -> String {
    format!("gui/{}", unsafe { libc::geteuid() })
}

fn launchctl(arguments: &[&OsStr]) -> bool {
    quiet(Command::new("/bin/launchctl").args(arguments))
}

fn loaded() -> bool {
    launchctl(&["print".as_ref(), format!("{}/{LABEL}", domain()).as_ref()])
}

fn wait_until(what: &str, mut done: impl FnMut() -> bool) -> Result<()> {
    let deadline = Instant::now() + Duration::from_secs(10);
    while !done() {
        ensure!(Instant::now() < deadline, "{what}");
        thread::sleep(Duration::from_millis(50));
    }
    Ok(())
}

fn stop_daemon() -> Result<()> {
    if loaded() {
        launchctl(&["bootout".as_ref(), format!("{}/{LABEL}", domain()).as_ref()]);
        wait_until("The old daemon does not stop", || !loaded())?;
    }
    Ok(())
}

fn running() -> bool {
    client::request(json!({"type": "Status"})).is_ok()
}

struct Options {
    from: PathBuf,
    claude: bool,
    codex: bool,
    /// Without a named agent, set up every one that is installed.
    find_agents: bool,
    allow_adhoc: bool,
    launchd: bool,
}

/// Tests run the daemon themselves.
fn with_launchd(arguments: &[&str]) -> bool {
    !(cfg!(feature = "testing") && arguments.contains(&"--no-launchd"))
}

fn options(arguments: &[&str]) -> Result<Options> {
    let mut options = Options {
        // The app carries everything the setup needs, next to this program.
        from: std::env::current_exe()?
            .parent()
            .unwrap_or(Path::new("/"))
            .into(),
        claude: false,
        codex: false,
        // Tests must never touch the real settings of the agents.
        find_agents: !cfg!(feature = "testing"),
        allow_adhoc: false,
        launchd: with_launchd(arguments),
    };
    let mut rest = arguments.iter();
    while let Some(&argument) = rest.next() {
        match argument {
            "--from" => {
                options.from = rest
                    .next()
                    .ok_or_else(|| anyhow!("--from needs a folder"))?
                    .into()
            }
            "--claude" => options.claude = true,
            "--codex" => options.codex = true,
            "--no-agents" => options.find_agents = false,
            "--allow-adhoc" => options.allow_adhoc = true,
            "--no-launchd" if cfg!(feature = "testing") => (),
            other => bail!("Unknown option: {other}"),
        }
    }
    options.find_agents &= !options.claude && !options.codex;
    ensure!(
        options.from.join("extension/manifest.json").is_file(),
        "Please install with the app or the install script"
    );
    Ok(options)
}

pub fn setup(arguments: &[&str]) -> Result<()> {
    ensure!(
        unsafe { libc::geteuid() } != 0,
        "Please do not install as root"
    );
    let options = options(arguments)?;
    let own = std::env::current_exe()?;
    ensure!(
        options.allow_adhoc || signed_by_developer(&own),
        "keyferry is not signed with a developer certificate. The keychain would ask again after every new build. To install anyway: --allow-adhoc"
    );
    let paths = Paths::discover()?;
    let home = Home::new(&paths)?;
    let binary = paths.installed_binary();

    private_dir(&paths.base)?;
    if own != binary {
        write(&binary, &fs::read(&own)?, 0o700)?;
    }
    replace_folder(&options.from.join("extension"), &paths.extension)?;
    if let Some(path) = &*LOGIN_PATH {
        write(
            &paths.config,
            &serde_json::to_vec_pretty(&json!({"path": path}))?,
            0o600,
        )?;
    }
    private_dir(&paths.chrome_profile)?;
    write(
        &host_manifest(&paths),
        &serde_json::to_vec_pretty(&json!({
            "name": HOST,
            "description": "Keyferry",
            "path": binary,
            "type": "stdio",
            "allowed_origins": [origin()],
        }))?,
        0o600,
    )?;
    let app = app_around(&options.from)?;
    if let Some(app) = &app {
        if options.launchd {
            // An open window of the old version would keep running next to the new one.
            let program = home.app.join("Contents/MacOS/Keyferry");
            let pattern = format!("^{}$", regex::escape(&program.to_string_lossy()));
            quiet(Command::new("/usr/bin/pkill").args(["-f", &pattern]));
        }
        if *app != home.app {
            replace_folder(app, &home.app)?;
        }
    }
    if home.link.parent().is_some_and(Path::is_dir) && replaceable(&home.link, &binary) {
        remove(&home.link)?;
        symlink(&binary, &home.link)?;
    }
    write(&home.agent, launch_agent(&paths).as_bytes(), 0o644)?;
    if options.launchd {
        stop_daemon()?;
        ensure!(
            launchctl(&["bootstrap".as_ref(), domain().as_ref(), home.agent.as_ref()]),
            "Could not register the daemon with launchd"
        );
        wait_until(
            "The daemon does not answer. For help: keyferry doctor",
            running,
        )?;
    }
    println!("✓ Keyferry is installed.");

    let skill = fs::read(options.from.join("skills/keyferry/SKILL.md"))?;
    for (wanted, client, name, target) in [
        (options.claude, "claude", "Claude Code", &home.claude_skill),
        (options.codex, "codex", "Codex", &home.codex_skill),
    ] {
        if wanted || (options.find_agents && installed(client)) {
            write(&target.join("SKILL.md"), &skill, 0o644)?;
            register(client, &binary)?;
            println!("✓ {name} knows Keyferry (MCP server and skill). New sessions will use it.");
        }
    }
    if app.is_some() {
        println!(
            "  Open the vault: open {}",
            quote(&home.app.to_string_lossy())
        );
        if options.launchd {
            // `-n`, because the app that started this setup may still be running.
            quiet(Command::new("/usr/bin/open").arg("-n").arg(&home.app));
        }
    }
    Ok(())
}

/// Free, already ours, or a link that leads nowhere.
fn replaceable(link: &Path, binary: &Path) -> bool {
    match link.read_link() {
        Ok(target) => target == binary || !link.exists(),
        Err(_) => link.symlink_metadata().is_err(),
    }
}

/// The app starts without the PATH of the shell, where the agents are found.
fn agent(client: &str) -> Command {
    let mut command = Command::new(client);
    if let Some(path) = &*LOGIN_PATH {
        command.env("PATH", path);
    }
    command
}

fn installed(client: &str) -> bool {
    quiet(agent(client).arg("--version"))
}

fn register(client: &str, binary: &Path) -> Result<()> {
    ensure!(installed(client), "{client} was not found");
    let scope: &[&str] = if client == "claude" {
        &["--scope", "user"]
    } else {
        &[]
    };
    // An older entry may point elsewhere; adding does not replace it.
    quiet(
        agent(client)
            .args(["mcp", "remove"])
            .args(scope)
            .arg("keyferry"),
    );
    ensure!(
        quiet(
            agent(client)
                .args(["mcp", "add"])
                .args(scope)
                .args(["keyferry", "--"])
                .arg(binary)
                .arg("mcp")
        ),
        "{client} did not accept the MCP server"
    );
    Ok(())
}

pub fn uninstall(arguments: &[&str]) -> Result<()> {
    let mut delete_data = false;
    let launchd = with_launchd(arguments);
    for &argument in arguments {
        match argument {
            "--delete-data" => delete_data = true,
            "--no-launchd" if cfg!(feature = "testing") => (),
            other => bail!("Unknown option: {other}"),
        }
    }
    let paths = Paths::discover()?;
    let home = Home::new(&paths)?;
    if delete_data {
        ensure!(
            make_approver(&paths)?.approve("permanently delete the vault with all its secrets")
                == ApprovalResult::Granted,
            "Approval denied"
        );
    }
    if launchd {
        stop_daemon()?;
    }
    if delete_data {
        // The keychain checks who asks, so our binary must still exist.
        keychain::delete(&paths.vault)?;
    }
    for (client, skill) in [("claude", &home.claude_skill), ("codex", &home.codex_skill)] {
        if skill.join("SKILL.md").is_file() {
            let scope: &[&str] = if client == "claude" {
                &["--scope", "user"]
            } else {
                &[]
            };
            quiet(
                agent(client)
                    .args(["mcp", "remove"])
                    .args(scope)
                    .arg("keyferry"),
            );
            remove(&skill.join("SKILL.md"))?;
            // Stays if the user keeps something of their own in it.
            let _ = fs::remove_dir(skill);
        }
    }
    if home
        .link
        .read_link()
        .is_ok_and(|target| target == paths.installed_binary())
    {
        remove(&home.link)?;
    }
    for path in [
        &home.agent,
        &home.app,
        &paths.extension,
        &paths.base.join("bin"),
        &host_manifest(&paths),
    ] {
        remove(path)?;
    }
    if delete_data {
        for path in [
            &paths.vault,
            &paths.chrome_profile,
            &paths.audit,
            &paths.audit.with_extension("jsonl"),
            &paths.config,
        ] {
            remove(path)?;
        }
        remove(&paths.base.join("daemon.log"))?;
        println!("✓ Keyferry and all secrets are deleted.");
    } else {
        println!("✓ Keyferry is removed. Your encrypted vault stays in:");
        println!("  {}", paths.base.display());
        println!("  To delete the vault as well, use keyferry uninstall --delete-data instead.");
    }
    Ok(())
}

pub fn doctor() -> Result<bool> {
    let paths = Paths::discover()?;
    let home = Home::new(&paths)?;
    let binary = paths.installed_binary();
    let manifest = fs::read_to_string(host_manifest(&paths)).unwrap_or_default();
    let reinstall = "Run the installation again";
    let checks = [
        ("Program installed", binary.is_file(), reinstall),
        (
            "Program signed",
            quiet(
                Command::new("/usr/bin/codesign")
                    .args(["--verify", "--strict"])
                    .arg(&binary),
            ),
            reinstall,
        ),
        (
            "Chrome extension installed",
            paths.extension.join("manifest.json").is_file(),
            reinstall,
        ),
        (
            "Chrome may talk to Keyferry",
            manifest.contains(EXTENSION_ID),
            reinstall,
        ),
        (
            "Google Chrome found",
            peer::verify_chrome(Path::new(chrome::APP)).is_ok(),
            "Install Google Chrome in /Applications",
        ),
        (
            "Daemon registered",
            home.agent.is_file() && loaded(),
            reinstall,
        ),
        (
            "Daemon answers",
            running(),
            "See the log: ~/Library/Application Support/Keyferry/daemon.log",
        ),
    ];
    for (name, passed, hint) in &checks {
        if *passed {
            println!("✓ {name}");
        } else {
            println!("✗ {name}\n  → {hint}");
        }
    }
    Ok(checks.iter().all(|(_, passed, _)| *passed))
}
