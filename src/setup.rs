//! Installation, removal and self-check for the current user.

use std::{
    ffi::{CString, OsStr},
    fs::{self, DirBuilder, OpenOptions},
    io::{self, Read, Write},
    os::unix::{
        ffi::OsStrExt,
        fs::{DirBuilderExt, OpenOptionsExt, PermissionsExt, symlink},
    },
    path::{Path, PathBuf},
    process::{Command, Stdio},
    sync::{LazyLock, mpsc},
    thread,
    time::{Duration, Instant},
};

use anyhow::{Context, Result, anyhow, bail, ensure};
use serde_json::json;

use crate::{
    approval::{ApprovalResult, Question, make_approver, quote},
    browser::{Browser, Choice},
    chrome, client, keychain,
    native_host::{self, EXTENSION_ID},
    paths::Paths,
    peer,
};

const LABEL: &str = "dev.keyferry.daemon";

/// Everything outside the base directory.
struct Home {
    agent: PathBuf,
    /// In the Applications folder of the Mac, and in the one of this user.
    apps: [PathBuf; 2],
    link: PathBuf,
    claude_skill: PathBuf,
    codex_skill: PathBuf,
    /// Claude Code reads every file in its rules folder.
    claude_rule: PathBuf,
    /// Codex reads this one file, which may hold rules of the user too.
    codex_rules: PathBuf,
}

impl Home {
    fn new(_paths: &Paths) -> Result<Self> {
        #[cfg(feature = "testing")]
        let (home, applications) = (_paths.base.join("home"), _paths.base.join("Applications"));
        #[cfg(not(feature = "testing"))]
        let (home, applications) = (crate::paths::user()?.home, PathBuf::from("/Applications"));
        Ok(Self {
            agent: home.join(format!("Library/LaunchAgents/{LABEL}.plist")),
            apps: [applications, home.join("Applications")]
                .map(|folder| folder.join("Keyferry.app")),
            link: home.join(".local/bin/keyferry"),
            claude_skill: home.join(".claude/skills/keyferry"),
            codex_skill: home.join(".codex/skills/keyferry"),
            claude_rule: home.join(".claude/rules/keyferry.md"),
            codex_rules: home.join(".codex/AGENTS.md"),
        })
    }

    /// Where the app belongs. Without rights for the common folder it is the user's own.
    fn app(&self) -> &Path {
        let [shared, own] = &self.apps;
        let writable = |folder: &Path| {
            CString::new(folder.as_os_str().as_bytes())
                .is_ok_and(|folder| unsafe { libc::access(folder.as_ptr(), libc::W_OK) } == 0)
        };
        if shared.parent().is_some_and(writable) {
            shared
        } else {
            own
        }
    }
}

fn host_manifest(paths: &Paths) -> PathBuf {
    native_host::manifest(&paths.chrome_profile)
}

fn private_dir(path: &Path) -> Result<()> {
    DirBuilder::new()
        .recursive(true)
        .mode(0o700)
        .create(path)
        .with_context(|| format!("Could not create the folder: {}", path.display()))
}

/// Replaces a file in one step. A running program keeps its old copy.
pub fn write(path: &Path, content: &[u8], mode: u32) -> Result<()> {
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

/// Starts the registered daemon if it is not running, and does no harm otherwise.
pub fn start_daemon() {
    if !cfg!(feature = "testing") {
        launchctl(&[
            "kickstart".as_ref(),
            format!("{}/{LABEL}", domain()).as_ref(),
        ]);
    }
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

/// After a change of the signature, macOS asks for the password before the new
/// daemon may read the master key. Typing it takes longer than starting a program.
fn wait_for_daemon() -> Result<()> {
    let started = Instant::now();
    let mut told = false;
    while !running() {
        let waited = started.elapsed();
        ensure!(
            waited < Duration::from_secs(10)
                || (waited < Duration::from_secs(300) && process_alive()),
            "The daemon does not answer. If macOS asked for your password, install again and choose “Always Allow”. For help: keyferry doctor"
        );
        if !told && waited > Duration::from_secs(4) {
            say!(
                "  macOS may ask for your password now, so the new version can open your vault. Choose “Always Allow”."
            );
            told = true;
        }
        thread::sleep(Duration::from_millis(50));
    }
    Ok(())
}

/// Whether launchd has the daemon running, even if it does not answer yet.
fn process_alive() -> bool {
    Command::new("/bin/launchctl")
        .args(["print", &format!("{}/{LABEL}", domain())])
        .output()
        .is_ok_and(|output| {
            String::from_utf8_lossy(&output.stdout)
                .lines()
                .any(|line| line == "\tstate = running")
        })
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
    native_host::allow(&host_manifest(&paths), &binary)?;
    let app = app_around(&options.from)?;
    if let Some(app) = &app {
        // Dragged into the right folder, it is already where it belongs.
        if app != home.app() {
            replace_folder(app, home.app())?;
        }
        // Two copies would only be confusing. A leftover one does no harm.
        for old in home.apps.iter().filter(|old| *old != home.app()) {
            let _ = remove(old);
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
        wait_for_daemon()?;
    }
    say!("✓ Keyferry is installed.");

    let skill = fs::read(options.from.join("skills/keyferry/SKILL.md"))?;
    let rule = fs::read_to_string(options.from.join("skills/rule.md"))?;
    for (wanted, client, name, target) in [
        (options.claude, "claude", "Claude Code", &home.claude_skill),
        (options.codex, "codex", "Codex", &home.codex_skill),
    ] {
        if wanted || (options.find_agents && installed(client)) {
            write(&target.join("SKILL.md"), &skill, 0o644)?;
            if client == "claude" {
                write(&home.claude_rule, rule.as_bytes(), 0o644)?;
            } else {
                set_section(&home.codex_rules, Some(&rule))?;
            }
            register(client, &binary)?;
            say!(
                "✓ {name} knows Keyferry (MCP server, skill and a rule for all projects). New sessions will use it."
            );
        }
    }
    if app.is_some() {
        say!(
            "  Open the vault: open {}",
            quote(&home.app().to_string_lossy())
        );
        if options.launchd {
            // An open window of the old version would keep running next to the new one.
            for app in &home.apps {
                let program = app.join("Contents/MacOS/Keyferry");
                let pattern = format!("^{}$", regex::escape(&program.to_string_lossy()));
                quiet(Command::new("/usr/bin/pkill").args(["-f", &pattern]));
            }
            // `-n`, because the app that started this setup may still be running.
            quiet(Command::new("/usr/bin/open").arg("-n").arg(home.app()));
        }
    }
    Ok(())
}

/// Whether Claude Code was set up with Keyferry, so it can be told what not to open.
pub fn claude_reads(paths: &Paths) -> bool {
    Home::new(paths).is_ok_and(|home| home.claude_rule.is_file())
}

/// Adds a rule to the settings of Claude Code that keeps its tools out of this file.
/// It stays when Keyferry is removed: the file still holds its values.
pub fn forbid_reading(paths: &Paths, file: &Path) -> Result<()> {
    let settings = Home::new(paths)?
        .claude_rule
        .ancestors()
        .nth(2)
        .ok_or_else(|| anyhow!("No settings folder"))?
        .join("settings.json");
    // Many people link this file to a folder of their own.
    let settings = settings.canonicalize().unwrap_or(settings);
    let (text, mode) = match fs::read_to_string(&settings) {
        Ok(text) => (text, fs::metadata(&settings)?.permissions().mode() & 0o777),
        Err(error) if error.kind() == io::ErrorKind::NotFound => ("{}".into(), 0o644),
        Err(error) => return Err(error.into()),
    };
    let mut all: serde_json::Value = serde_json::from_str(&text)?;
    let deny = all
        .as_object_mut()
        .ok_or_else(|| anyhow!("Invalid settings"))?
        .entry("permissions")
        .or_insert_with(|| json!({}))
        .as_object_mut()
        .ok_or_else(|| anyhow!("Invalid settings"))?
        .entry("deny")
        .or_insert_with(|| json!([]))
        .as_array_mut()
        .ok_or_else(|| anyhow!("Invalid settings"))?;
    let rule = json!(read_rule(file));
    if !deny.contains(&rule) {
        deny.push(rule);
        let mut text = serde_json::to_vec_pretty(&all)?;
        text.push(b'\n');
        write(&settings, &text, mode)?;
    }
    Ok(())
}

/// Two slashes mean the root of the disk. The characters of patterns become `?`,
/// which stands for any one character.
fn read_rule(file: &Path) -> String {
    let path = file
        .to_string_lossy()
        .replace(['*', '?', '[', ']', '\\'], "?");
    format!("Read(/{path})")
}

const SECTION: [&str; 2] = ["<!-- keyferry:start -->", "<!-- keyferry:end -->"];

/// Replaces our own section of a file that belongs to the user, or takes it out.
fn set_section(file: &Path, text: Option<&str>) -> Result<()> {
    // Many people link such files to a folder of their own.
    let file = &file.canonicalize().unwrap_or_else(|_| file.to_owned());
    let old = match fs::read_to_string(file) {
        Err(error) if error.kind() == io::ErrorKind::NotFound => String::new(),
        found => found.with_context(|| format!("Could not read: {}", file.display()))?,
    };
    let [start, end] = SECTION;
    let (before, after) = match old.split_once(start) {
        Some((before, rest)) => (
            before,
            rest.split_once(end)
                .with_context(|| format!("{} has no line {end}", file.display()))?
                .1,
        ),
        None => (old.as_str(), ""),
    };
    let section = text.map(|text| format!("{start}\n{}\n{end}", text.trim()));
    let new = [
        before.trim_end(),
        section.as_deref().unwrap_or(""),
        after.trim(),
    ]
    .into_iter()
    .filter(|part| !part.trim().is_empty())
    .collect::<Vec<_>>()
    .join("\n\n");
    if new.trim() == old.trim() {
        return Ok(());
    }
    if new.is_empty() {
        return remove(file);
    }
    let mode = file
        .metadata()
        .map_or(0o644, |found| found.permissions().mode() & 0o777);
    write(file, format!("{new}\n").as_bytes(), mode)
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
            make_approver(&paths)?.approve(&Question::new(
                "Delete the vault?",
                "All its secrets are gone for good.",
                "permanently delete the vault with all its secrets",
            )) == ApprovalResult::Granted,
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
    remove(&home.claude_rule)?;
    set_section(&home.codex_rules, None)?;
    Choice::new(&paths)?.set(Browser::Default, &paths.installed_binary())?;
    if home
        .link
        .read_link()
        .is_ok_and(|target| target == paths.installed_binary())
    {
        remove(&home.link)?;
    }
    for path in [
        &home.agent,
        &home.apps[0],
        &home.apps[1],
        &paths.extension,
        &paths.incoming,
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
        say!("✓ Keyferry and all secrets are deleted.");
    } else {
        say!("✓ Keyferry is removed. Your encrypted vault stays in:");
        say!("  {}", paths.base.display());
        say!("  To delete the vault as well, use keyferry uninstall --delete-data instead.");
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
            "Browser found",
            Choice::new(&paths)?.get() == Browser::Default
                || peer::verify_chrome(Path::new(chrome::APP)).is_ok(),
            "Install Google Chrome in /Applications, or choose your default browser in the settings",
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
            say!("✓ {name}");
        } else {
            say!("✗ {name}\n  → {hint}");
        }
    }
    Ok(checks.iter().all(|(_, passed, _)| *passed))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn section_leaves_the_rest_of_the_file_alone() {
        let folder = tempfile::tempdir().unwrap();
        let (real, file) = (
            folder.path().join("real.md"),
            folder.path().join("AGENTS.md"),
        );
        symlink(&real, &file).unwrap();
        fs::write(&real, "# Mine\n\nBe kind.\n").unwrap();
        fs::set_permissions(&real, fs::Permissions::from_mode(0o600)).unwrap();
        set_section(&file, Some("one\n")).unwrap();
        let text = fs::read_to_string(&real).unwrap();
        let [start, end] = SECTION;
        assert_eq!(text, format!("# Mine\n\nBe kind.\n\n{start}\none\n{end}\n"));

        fs::write(&real, format!("{text}\nLater rule.\n")).unwrap();
        set_section(&file, Some("two")).unwrap();
        let text = fs::read_to_string(&real).unwrap();
        assert!(text.contains("two") && !text.contains("one") && text.ends_with("Later rule.\n"));
        assert_eq!(real.metadata().unwrap().permissions().mode() & 0o777, 0o600);

        set_section(&file, None).unwrap();
        assert_eq!(
            fs::read_to_string(&file).unwrap(),
            "# Mine\n\nBe kind.\n\nLater rule.\n"
        );
        assert!(file.symlink_metadata().unwrap().is_symlink());

        // A damaged section is for the user to look at.
        fs::write(&real, format!("{start}\nhalf")).unwrap();
        assert!(set_section(&file, Some("two")).is_err());
        assert_eq!(fs::read_to_string(&real).unwrap(), format!("{start}\nhalf"));

        let new = folder.path().join("new.md");
        set_section(&new, None).unwrap();
        assert!(!new.exists());
        set_section(&new, Some("one")).unwrap();
        set_section(&new, None).unwrap();
        assert!(!new.exists());
    }

    #[test]
    fn all_parts_have_the_same_version() {
        let manifest: serde_json::Value =
            serde_json::from_str(include_str!("../extension/manifest.json")).unwrap();
        assert_eq!(manifest["version"], env!("CARGO_PKG_VERSION"));
        assert!(include_str!("../app/Info.plist").contains(concat!(
            "<string>",
            env!("CARGO_PKG_VERSION"),
            "</string>"
        )));
    }
}
