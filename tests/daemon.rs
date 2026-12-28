#![cfg(feature = "testing")]

use std::{
    ffi::{CStr, OsStr},
    fs,
    io::{Read, Write},
    os::unix::{ffi::OsStrExt, fs::PermissionsExt},
    path::{Path, PathBuf},
    process::{Child, Command, Stdio},
    ptr,
    sync::OnceLock,
    thread,
    time::{Duration, Instant},
};

use core_foundation::base::TCFType;
use core_foundation_sys::base::CFRelease;
use security_framework::os::macos::keychain::SecKeychain;
use security_framework_sys::{
    base::errSecItemNotFound, keychain::SecKeychainFindGenericPassword,
    keychain_item::SecKeychainItemDelete,
};
use serde_json::{Value, json};
use sha2::{Digest, Sha256};
use tempfile::TempDir;

const BINARY: &str = env!("CARGO_BIN_EXE_keyferry");
const SERVICE: &str = "dev.keyferry.testing.master-key";
const VALUE: &str = "github_pat_Az_TOKENVALUE_1234567890_xqYgDLaBcDeFG";
const NAME: &str = "test-token";

struct Fixture {
    directory: TempDir,
    daemon: Child,
}

impl Fixture {
    fn start(approval: &str) -> Self {
        let directory = tempfile::Builder::new()
            .prefix("kf-")
            .tempdir_in("/tmp")
            .unwrap();
        fs::set_permissions(directory.path(), fs::Permissions::from_mode(0o700)).unwrap();
        let opener = directory.path().join("open");
        fs::write(&opener, "#!/bin/sh\necho \"$@\" >> \"$0ed\"\n").unwrap();
        fs::set_permissions(&opener, fs::Permissions::from_mode(0o700)).unwrap();
        let daemon = Command::new(BINARY)
            .arg("daemon")
            .env("KEYFERRY_HOME", directory.path())
            .env("KEYFERRY_TEST_APPROVAL", approval)
            .env("KEYFERRY_TEST_OPEN", opener)
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::piped())
            .spawn()
            .unwrap();
        let mut fixture = Self { directory, daemon };
        poll(Duration::from_secs(5), || {
            if let Some(status) = fixture.daemon.try_wait().unwrap() {
                let mut error = String::new();
                fixture
                    .daemon
                    .stderr
                    .take()
                    .unwrap()
                    .read_to_string(&mut error)
                    .unwrap();
                panic!("daemon exited during startup ({status}): {error}");
            }
            fixture
                .path()
                .join("daemon.sock")
                .symlink_metadata()
                .is_ok_and(|metadata| metadata.permissions().mode() & 0o777 == 0o600)
        });
        fixture
    }

    fn path(&self) -> &Path {
        self.directory.path()
    }

    fn request(&self, request: Value) -> Value {
        let mut client = Command::new(BINARY)
            .arg("raw-request")
            .env("KEYFERRY_HOME", self.path())
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .spawn()
            .unwrap();
        client
            .stdin
            .take()
            .unwrap()
            .write_all(&serde_json::to_vec(&request).unwrap())
            .unwrap();
        let output = client.wait_with_output().unwrap();
        assert!(
            output.status.success(),
            "{}",
            String::from_utf8_lossy(&output.stderr)
        );
        serde_json::from_slice(&output.stdout).unwrap()
    }

    fn seed(&self) {
        assert_eq!(
            self.request(json!({"type": "TestSeed", "name": NAME, "value": VALUE})),
            json!({"ok": true})
        );
    }

    fn run(&self, argv: &[&str], timeout: u64) -> Value {
        self.request(json!({"type": "Run", "argv": argv, "cwd": self.path(), "env": {"T": NAME}, "timeout_secs": timeout }))
    }

    fn approvals(&self) -> Vec<String> {
        fs::read_to_string(self.path().join("test-approvals.log"))
            .unwrap()
            .lines()
            .map(str::to_owned)
            .collect()
    }
}

impl Drop for Fixture {
    fn drop(&mut self) {
        if self.daemon.try_wait().ok().flatten().is_none() {
            unsafe { libc::kill(self.daemon.id() as i32, libc::SIGTERM) };
            let deadline = Instant::now() + Duration::from_secs(3);
            while Instant::now() < deadline {
                if self.daemon.try_wait().ok().flatten().is_some() {
                    break;
                }
                thread::sleep(Duration::from_millis(10));
            }
            if self.daemon.try_wait().ok().flatten().is_none() {
                let _ = self.daemon.kill();
            }
            let _ = self.daemon.wait();
        }
        let result = delete_key(self.path());
        if let Err(message) = result {
            if thread::panicking() {
                eprintln!("{message}");
            } else {
                panic!("{message}");
            }
        }
    }
}

fn delete_key(base: &Path) -> Result<(), String> {
    static KEYCHAIN: OnceLock<PathBuf> = OnceLock::new();
    let login = KEYCHAIN.get_or_init(|| unsafe {
        let account = libc::getpwuid(libc::geteuid());
        assert!(!account.is_null());
        Path::new(OsStr::from_bytes(
            CStr::from_ptr((*account).pw_dir).to_bytes(),
        ))
        .join("Library/Keychains/login.keychain-db")
    });
    let vault = base.join("vault.bin");
    let account = hex::encode(&Sha256::digest(vault.as_os_str().as_bytes())[..16]);
    let keychain = SecKeychain::open(login)
        .map_err(|error| format!("test keychain cleanup: open failed ({})", error.code()))?;
    let mut item = ptr::null_mut();
    let status = unsafe {
        SecKeychainFindGenericPassword(
            keychain.as_CFTypeRef(),
            SERVICE.len() as u32,
            SERVICE.as_ptr().cast(),
            account.len() as u32,
            account.as_ptr().cast(),
            ptr::null_mut(),
            ptr::null_mut(),
            &mut item,
        )
    };
    if status == errSecItemNotFound {
        return Ok(());
    }
    if status != 0 || item.is_null() {
        return Err(format!("test keychain cleanup: lookup failed ({status})"));
    }
    let status = unsafe {
        let status = SecKeychainItemDelete(item);
        CFRelease(item.cast());
        status
    };
    if status == 0 {
        Ok(())
    } else {
        Err(format!("test keychain cleanup: delete failed ({status})"))
    }
}

fn poll(duration: Duration, mut condition: impl FnMut() -> bool) {
    let deadline = Instant::now() + duration;
    while !condition() {
        assert!(Instant::now() < deadline, "condition timed out");
        thread::sleep(Duration::from_millis(10));
    }
}

#[test]
fn an_open_prompt_blocks_only_new_commands() {
    let fixture = Fixture::start("slow");
    fixture.seed();
    assert_eq!(fixture.run(&["/usr/bin/true"], 5)["exit_code"], 0);
    thread::scope(|scope| {
        let second = scope.spawn(|| fixture.run(&["/bin/echo", "second"], 5));
        poll(Duration::from_secs(5), || fixture.approvals().len() == 2);

        // This one queues behind the prompt, then its caller goes away.
        let marker = fixture.path().join("abandoned");
        let mut gone = Command::new(BINARY)
            .arg("raw-request")
            .env("KEYFERRY_HOME", fixture.path())
            .stdin(Stdio::piped())
            .stdout(Stdio::null())
            .spawn()
            .unwrap();
        let request = json!({"type": "Run", "argv": ["/usr/bin/touch", marker], "cwd": fixture.path(), "env": {"T": NAME}, "timeout_secs": 5});
        gone.stdin
            .take()
            .unwrap()
            .write_all(&serde_json::to_vec(&request).unwrap())
            .unwrap();
        thread::sleep(Duration::from_millis(300));
        gone.kill().unwrap();
        gone.wait().unwrap();

        let started = Instant::now();
        assert_eq!(fixture.run(&["/usr/bin/true"], 5)["exit_code"], 0);
        assert!(started.elapsed() < Duration::from_millis(700));
        assert!(!second.is_finished());
        assert_eq!(second.join().unwrap()["exit_code"], 0);
        thread::sleep(Duration::from_millis(300));
        assert_eq!(fixture.approvals().len(), 2);
        assert!(!marker.exists());
    });
}

#[test]
fn empty_list_and_capture_parent_check() {
    let fixture = Fixture::start("deny");
    assert_eq!(
        fixture.request(json!({"type": "List"})),
        json!({"secrets": []})
    );
    let list = Command::new(BINARY)
        .arg("list")
        .env("KEYFERRY_HOME", fixture.path())
        .output()
        .unwrap();
    assert!(list.status.success());
    assert_eq!(
        String::from_utf8(list.stdout).unwrap().trim(),
        "No secrets stored."
    );
    for request in [
        json!({"type":"Capture", "request_id":"unused", "origin":"https://github.com", "value":VALUE}),
        json!({"type":"CurrentCapture", "origin":"https://github.com"}),
    ] {
        let response = fixture.request(request);
        assert!(
            response["error"]
                .as_str()
                .unwrap()
                .contains("Chrome that Keyferry opened")
        );
    }
}

#[test]
fn rejects_foreign_client_before_reading() {
    let fixture = Fixture::start("deny");
    let output = Command::new("python3")
        .arg("-c")
        .arg(
            r#"
import socket, sys
with socket.socket(socket.AF_UNIX) as client:
    client.settimeout(2)
    client.connect(sys.argv[1])
    try:
        assert client.recv(1) == b''
    except ConnectionResetError:
        pass
"#,
        )
        .arg(fixture.path().join("daemon.sock"))
        .output()
        .unwrap();
    assert!(
        output.status.success(),
        "{}",
        String::from_utf8_lossy(&output.stderr)
    );
}

#[test]
fn own_secrets_can_be_added_replaced_and_copied_without_showing_a_value() {
    const NEW: &str = "sk_test_Zy9Xw8Vu7Ts6Rq5Po4Nm";
    let fixture = Fixture::start("allow");
    let add = |name: &str, value: &str| {
        fixture.request(json!({"type": "Add", "name": name, "value": value, "expires_on": "2030-01-31", "note": "Test account"}))
    };
    assert_eq!(
        add(NAME, "\n sk_test_Ab1Cd2Ef3Gh4Ij5Kl6Mn7\n"),
        json!({"ok": true})
    );
    assert!(
        add(NAME, NEW)["error"]
            .as_str()
            .unwrap()
            .contains("already taken")
    );
    assert!(add("Wrong!", NEW)["error"].is_string());
    let short = add("short", "secret1");
    assert!(!short.to_string().contains("secret1"), "{short}");

    let secret = fixture.request(json!({"type": "List"}))["secrets"][0].clone();
    assert_eq!(secret["provider"], "stripe-test");
    assert_eq!(secret["note"], "Test account");
    assert!(secret.get("value").is_none());
    assert!(secret["expires_at"].as_str().unwrap().starts_with("2030-0"));

    // An exact day, confirmed by the user, and never one that has passed.
    let expire = |date: &str| {
        fixture.request(json!({"type": "SetExpiry", "name": NAME, "expires_on": date}))
    };
    assert!(
        expire("2020-01-01")["error"]
            .as_str()
            .unwrap()
            .contains("past")
    );
    assert_eq!(expire("2031-05-31"), json!({"ok": true}));
    assert!(fixture.approvals().last().unwrap().contains("2031-05-31"));
    let dated = fixture.request(json!({"type": "List"}))["secrets"][0].clone();
    assert!(dated["expires_at"].as_str().unwrap().starts_with("2031-0"));
    assert_eq!(dated["id"], secret["id"]);

    assert_eq!(fixture.run(&["/usr/bin/printenv", "T"], 2)["exit_code"], 0);
    let approvals = fixture.approvals().len();
    assert_eq!(
        fixture.request(json!({"type": "Replace", "name": NAME, "value": NEW})),
        json!({"ok": true})
    );
    let replaced = fixture.request(json!({"type": "List"}))["secrets"][0].clone();
    assert_eq!(replaced["id"], secret["id"]);
    assert!(replaced["expires_at"].is_null());
    // The approval belongs to the secret, not to its value.
    let script = "[ \"$T\" = sk_test_Zy9Xw8Vu7Ts6Rq5Po4Nm ]";
    assert_eq!(fixture.run(&["/usr/bin/printenv", "T"], 2)["exit_code"], 0);
    assert_eq!(fixture.approvals().len(), approvals + 1);
    assert_eq!(fixture.run(&["/bin/sh", "-c", script], 2)["exit_code"], 0);

    assert_eq!(
        fixture.request(json!({"type": "Copy", "name": NAME})),
        json!({"clears_in_secs": 30})
    );
    assert!(fixture.approvals().last().unwrap().contains("clipboard"));

    let approvals = fixture.request(json!({"type": "ListApprovals"}));
    let key = approvals["approvals"][0]["key"].clone();
    assert_eq!(
        fixture.request(json!({"type": "ForgetApproval", "key": key})),
        json!({"ok": true})
    );
    let history = fixture.request(json!({"type": "History", "limit": 3}));
    let events = history["history"].as_array().unwrap();
    assert_eq!(events.len(), 3);
    assert_eq!(events[0]["event"], "approval_removed");
    assert_eq!(events[1]["event"], "copied");
    for file in ["audit.log", "vault.bin", "test-approvals.log"] {
        let bytes = fs::read(fixture.path().join(file)).unwrap();
        // The script above names the value on purpose; the log must redact it.
        assert!(
            !bytes.windows(NEW.len()).any(|part| part == NEW.as_bytes()),
            "{file}"
        );
    }
}

#[test]
fn denied_copy_replace_and_remove_change_nothing() {
    let fixture = Fixture::start("deny");
    fixture.seed();
    let before = fixture.request(json!({"type": "List"}));
    for request in [
        json!({"type": "Copy", "name": NAME}),
        json!({"type": "Replace", "name": NAME, "value": "another-value"}),
        json!({"type": "Remove", "name": NAME}),
        json!({"type": "SetFullAuto", "on": true}),
    ] {
        assert_eq!(
            fixture.request(request),
            json!({"error": "Approval denied"})
        );
    }
    assert_eq!(fixture.request(json!({"type": "List"})), before);
    assert_eq!(
        fixture.request(json!({"type": "Browser"}))["full_auto"],
        false
    );
}

#[test]
fn linked_secret_stays_in_the_password_manager() {
    const VALUE: &str = "sk_test_aB3dE5gH7jK9mN2pQ4rS";
    const REFERENCE: &str = "op://Arbeit/Stripe/key";
    let fixture = Fixture::start("allow");
    let op = fixture.path().join("op");
    let script = |body: &str| {
        fs::write(&op, format!("#!/bin/sh\n{body}\n")).unwrap();
        fs::set_permissions(&op, fs::Permissions::from_mode(0o700)).unwrap();
    };
    script("echo hidden >&2; exit 1");
    let add = json!({"type": "Add", "name": "stripe-shop", "value": REFERENCE, "project": " Shop ", "environment": "production"});
    let failed = fixture.request(add.clone());
    assert!(failed["error"].as_str().unwrap().contains("1Password"));
    assert!(!failed.to_string().contains("hidden"));
    script(&format!(
        "[ \"$*\" = 'read --no-newline {REFERENCE}' ] && printf %s {VALUE}"
    ));
    assert_eq!(fixture.request(add), json!({"ok": true}));
    let list = fixture.request(json!({"type": "List"}));
    let entry = &list["secrets"][0];
    assert_eq!(entry["provider"], "stripe-test");
    assert_eq!(entry["project"], "Shop");
    assert_eq!(entry["source"], "1password");
    assert_eq!(entry["environment"], "production");
    assert!(!list.to_string().contains("op://"));

    let run = json!({
        "type": "Run", "argv": ["/usr/bin/printenv", "KEY"],
        "env": {"KEY": "stripe-shop"}, "cwd": fixture.path(), "timeout_secs": 5,
    });
    let result = fixture.request(run.clone());
    assert_eq!(result["stdout"], "[keyferry:stripe-shop]\n", "{result}");
    let approvals = fixture.approvals();
    assert_eq!(approvals.len(), 1);
    assert!(approvals[0].contains("(Production, as KEY)"));

    // Notes and projects change without touching value or approvals.
    let update =
        json!({"type": "Update", "name": "stripe-shop", "note": "Checkout", "project": ""});
    assert_eq!(fixture.request(update), json!({"ok": true}));
    let list = fixture.request(json!({"type": "List"}));
    assert_eq!(list["secrets"][0]["project"], Value::Null);
    assert_eq!(list["secrets"][0]["note"], "Checkout");
    assert_eq!(fixture.request(run.clone())["exit_code"], 0);
    assert_eq!(fixture.approvals().len(), 1);

    script("exit 1");
    assert!(fixture.request(run)["error"].is_string());
    for file in ["vault.bin", "audit.log"] {
        let bytes = fs::read(fixture.path().join(file)).unwrap();
        for text in [VALUE, REFERENCE, "stripe-shop", "Checkout"] {
            assert!(
                !bytes
                    .windows(text.len())
                    .any(|part| part == text.as_bytes())
            );
        }
    }
}

#[test]
fn key_file_exists_only_in_memory_and_only_while_the_command_runs() {
    let fixture = Fixture::start("allow");
    fixture.seed();
    let run = |files: Value| {
        fixture.request(json!({
            "type": "Run", "cwd": fixture.path(), "env": {"T": NAME}, "as_files": files, "timeout_secs": 10,
            "argv": ["/bin/sh", "-c", "echo \"$T\"; /usr/bin/stat -f %Lp \"$T\"; /bin/cat \"$T\"; /bin/df \"$T\" | /usr/bin/tail -1"],
        }))
    };
    let output = run(json!(["T"]));
    assert_eq!(output["exit_code"], 0, "{output}");
    let stdout = output["stdout"].as_str().unwrap();
    let path = Path::new(stdout.lines().next().unwrap());
    assert!(path.starts_with(fixture.path()) && path.ends_with("T"));
    assert!(stdout.contains("\n600\n") && stdout.contains(&format!("[keyferry:{NAME}]")));
    assert!(stdout.contains("/dev/disk") && !stdout.contains(VALUE));
    assert!(!path.parent().unwrap().exists());
    let device = stdout.lines().last().unwrap().split_whitespace().next();
    assert!(!Path::new(device.unwrap()).exists());
    assert_eq!(fixture.approvals().len(), 1);

    // The same command with the value itself is a different one.
    run(json!([]));
    assert_eq!(fixture.approvals().len(), 2);
    assert!(run(json!(["OTHER"]))["error"].is_string());
}

#[test]
fn denied_run_is_not_cached() {
    let fixture = Fixture::start("deny");
    fixture.seed();
    assert_eq!(
        fixture.run(&["/usr/bin/printenv", "T"], 2),
        json!({"error": "Approval denied"})
    );
    assert_eq!(fixture.approvals().len(), 1);
    assert_eq!(
        fixture.request(json!({"type": "ListApprovals"})),
        json!({"approvals": []})
    );
}

#[test]
fn caches_exact_command_and_redacts_values() {
    let fixture = Fixture::start("allow");
    fixture.seed();
    for _ in 0..2 {
        let result = fixture.run(&["/usr/bin/printenv", "T"], 2);
        assert_eq!(result["exit_code"], 0, "{result}");
        assert_eq!(result["stdout"], "[keyferry:test-token]\n");
    }
    assert_eq!(fixture.approvals().len(), 1);
    let result = fixture.run(&["/usr/bin/printenv", "T", "T"], 2);
    // macOS ignores the second name; what counts is the new prompt.
    assert_eq!(result["stdout"], "[keyferry:test-token]\n");
    assert_eq!(fixture.approvals().len(), 2);
    let result = fixture.run(&["/bin/sh", "-c", "printf %s \"$T\" | base64"], 2);
    assert_eq!(result["exit_code"], 0, "{result}");
    assert_eq!(
        result["stdout"].as_str().unwrap().trim(),
        "[keyferry:test-token]"
    );
    assert_eq!(fixture.approvals().len(), 3);

    let history = fixture.request(json!({"type": "History", "limit": 100}));
    let events = history["history"].as_array().unwrap();
    assert_eq!(
        events
            .iter()
            .filter(|event| event["event"] == "run")
            .count(),
        4
    );
    assert!(!history.to_string().contains("printf"));
    let audit = fs::read_to_string(fixture.path().join("audit.log")).unwrap();
    assert!(!audit.contains("event") && !audit.contains("test-token"));
    assert_no_plaintext(fixture.path());
    assert_eq!(
        fixture.request(json!({"type": "ClearApprovals"})),
        json!({"ok": true})
    );
    assert_eq!(
        fixture.request(json!({"type": "ListApprovals"})),
        json!({"approvals": []})
    );
    assert_eq!(
        fixture.request(json!({"type": "Remove", "name": NAME})),
        json!({"ok": true})
    );
    assert_eq!(
        fixture.request(json!({"type": "List"})),
        json!({"secrets": []})
    );
}

fn assert_no_plaintext(dir: &Path) {
    for entry in fs::read_dir(dir).unwrap() {
        let entry = entry.unwrap();
        let kind = entry.file_type().unwrap();
        if kind.is_dir() {
            assert_no_plaintext(&entry.path());
        } else if kind.is_file() {
            let bytes = fs::read(entry.path()).unwrap();
            assert!(
                !bytes
                    .windows(VALUE.len())
                    .any(|window| window == VALUE.as_bytes()),
                "plaintext in {}",
                entry.path().display()
            );
        }
    }
}

fn process_gone(pid: libc::pid_t) -> bool {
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
    read != size || unsafe { info.assume_init() }.pbi_status == libc::SZOMB
}

#[test]
fn kills_grandchildren_on_timeout_and_on_leader_exit() {
    let fixture = Fixture::start("allow");
    fixture.seed();
    for (script, timed_out) in [
        ("/bin/sleep 20 & echo $!; wait", true),
        ("/bin/sleep 20 & echo $!", false),
    ] {
        let begin = Instant::now();
        let result = fixture.run(&["/bin/sh", "-c", script], 1);
        assert_eq!(result["timed_out"], timed_out, "{result}");
        assert!(begin.elapsed() < Duration::from_secs(4));
        let grandchild: libc::pid_t = result["stdout"].as_str().unwrap().trim().parse().unwrap();
        poll(Duration::from_secs(2), || process_gone(grandchild));
    }
}

/// An agent session: the MCP server with its two pipes.
struct Session {
    child: Child,
    input: std::process::ChildStdin,
    output: std::io::Lines<std::io::BufReader<std::process::ChildStdout>>,
    id: u64,
}

impl Session {
    fn start(program: &Path, home: &Path) -> Self {
        let mut child = Command::new(program)
            .arg("mcp")
            .env("KEYFERRY_HOME", home)
            .current_dir(home)
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .spawn()
            .unwrap();
        let input = child.stdin.take().unwrap();
        let output = std::io::BufRead::lines(std::io::BufReader::new(child.stdout.take().unwrap()));
        let mut session = Self {
            child,
            input,
            output,
            id: 0,
        };
        session.call("initialize", json!({"protocolVersion": "2025-11-25", "capabilities": {}, "clientInfo": {"name": "test", "version": "0"}}));
        writeln!(
            session.input,
            "{}",
            json!({"jsonrpc": "2.0", "method": "notifications/initialized"})
        )
        .unwrap();
        session
    }

    fn call(&mut self, method: &str, params: Value) -> Value {
        self.id += 1;
        writeln!(
            self.input,
            "{}",
            json!({"jsonrpc": "2.0", "id": self.id, "method": method, "params": params})
        )
        .unwrap();
        let line = self.output.next().unwrap().unwrap();
        serde_json::from_str::<Value>(&line).unwrap()["result"].take()
    }

    fn tool(&mut self, name: &str, arguments: Value) -> Value {
        self.call("tools/call", json!({"name": name, "arguments": arguments}))
    }
}

impl Drop for Session {
    fn drop(&mut self) {
        let _ = self.child.kill();
        let _ = self.child.wait();
    }
}

#[test]
fn a_session_survives_an_update_and_a_restart() {
    let mut fixture = Fixture::start("allow");
    fixture.seed();
    let program = fixture.path().join("keyferry");
    fs::copy(BINARY, &program).unwrap();
    let mut session = Session::start(&program, fixture.path());
    let list = |session: &mut Session| {
        session.tool("list_secrets", json!({}))["structuredContent"]["secrets"][0]["name"].take()
    };
    assert_eq!(list(&mut session), NAME);

    // The new program notes that it was asked, then does its work.
    let asked = fixture.path().join("asked");
    fs::remove_file(&program).unwrap();
    fs::write(
        &program,
        format!(
            "#!/bin/sh\necho \"$1\" >> '{}'\nexec '{BINARY}' \"$@\"\n",
            asked.display()
        ),
    )
    .unwrap();
    fs::set_permissions(&program, fs::Permissions::from_mode(0o700)).unwrap();
    assert_eq!(list(&mut session), NAME);
    assert_eq!(fs::read_to_string(&asked).unwrap(), "relay\n");
    let run = session.tool(
        "run_with_secrets",
        json!({"argv": ["/usr/bin/printenv", "T"], "env": {"T": NAME}}),
    );
    assert_eq!(
        run["structuredContent"]["stdout"],
        "[keyferry:test-token]\n"
    );

    // While the daemon restarts, a request waits instead of failing.
    unsafe { libc::kill(fixture.daemon.id() as i32, libc::SIGTERM) };
    fixture.daemon.wait().unwrap();
    let home = fixture.path().to_owned();
    let restart = thread::spawn(move || {
        thread::sleep(Duration::from_millis(800));
        Command::new(BINARY)
            .arg("daemon")
            .env("KEYFERRY_HOME", home)
            .env("KEYFERRY_TEST_APPROVAL", "allow")
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .spawn()
            .unwrap()
    });
    let name = list(&mut session);
    fixture.daemon = restart.join().unwrap();
    assert_eq!(name, NAME);
}

#[test]
fn a_relay_ends_with_its_session_and_takes_only_requests_of_agents() {
    let fixture = Fixture::start("slow");
    fixture.seed();
    let marker = fixture.path().join("abandoned");
    let request = json!({"type": "Run", "argv": ["/usr/bin/touch", marker], "cwd": fixture.path(), "env": {"T": NAME}, "timeout_secs": 5});
    assert_eq!(fixture.run(&["/usr/bin/true"], 5)["exit_code"], 0);
    thread::scope(|scope| {
        let first = scope.spawn(|| fixture.run(&["/bin/echo", "first"], 5));
        poll(Duration::from_secs(5), || fixture.approvals().len() == 2);
        // Waits behind the open prompt when its session ends.
        let mut relay = Command::new(BINARY)
            .arg("relay")
            .env("KEYFERRY_HOME", fixture.path())
            .stdin(Stdio::piped())
            .stdout(Stdio::null())
            .spawn()
            .unwrap();
        let mut input = relay.stdin.take().unwrap();
        writeln!(input, "{request}").unwrap();
        thread::sleep(Duration::from_millis(300));
        drop(input);
        assert_eq!(relay.wait().unwrap().code(), Some(1));
        assert!(!first.is_finished());
        assert_eq!(first.join().unwrap()["exit_code"], 0);
    });
    thread::sleep(Duration::from_millis(300));
    assert_eq!(fixture.approvals().len(), 2);
    assert!(!marker.exists());

    let mut refused = Command::new(BINARY)
        .arg("relay")
        .env("KEYFERRY_HOME", fixture.path())
        .stdin(Stdio::piped())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .spawn()
        .unwrap();
    writeln!(
        refused.stdin.take().unwrap(),
        "{}",
        json!({"type": "Copy", "name": NAME})
    )
    .unwrap();
    assert!(!refused.wait().unwrap().success());
}

#[test]
fn a_file_goes_into_the_vault_and_is_deleted() {
    let fixture = Fixture::start("allow");
    let mut session = Session::start(Path::new(BINARY), fixture.path());
    let file = fixture.path().join("signing.txt");
    let value = format!(
        "-----BEGIN {} KEY-----\nabc\ndef\n-----END {0} KEY-----\n",
        "PRIVATE"
    );
    fs::write(&file, &value).unwrap();

    let link = fixture.path().join("link");
    std::os::unix::fs::symlink(&file, &link).unwrap();
    for (name, path) in [("signing", &link), ("Not Valid", &file)] {
        let reply = session.tool("store_secret_file", json!({"name": name, "path": path}));
        assert_eq!(reply["isError"], true);
        assert!(file.exists());
    }

    let kept = session.tool(
        "store_secret_file",
        json!({"name": "kept", "path": file, "keep_file": true}),
    );
    assert_eq!(kept["structuredContent"]["file_deleted"], false);
    assert!(file.exists());
    let stored = session.tool(
        "store_secret_file",
        json!({"name": "signing", "path": file, "project": "Shop", "environment": "production", "description": "Signs updates"}),
    );
    assert_eq!(
        stored["structuredContent"],
        json!({"stored": "signing", "file_deleted": true})
    );
    assert!(!stored.to_string().contains("abc"));
    assert!(!file.exists());

    let digest = session.tool(
        "run_with_secrets",
        json!({"argv": ["/bin/sh", "-c", "/usr/bin/shasum -a 256 < \"$KEY\""], "env": {"KEY": "signing"}, "as_files": ["KEY"]}),
    );
    assert!(
        digest["structuredContent"]["stdout"]
            .as_str()
            .unwrap()
            .starts_with(&hex::encode(Sha256::digest(&value)))
    );
}

/// Copies text to the clipboard that only the tests use.
fn copy(home: &Path, text: &str, concealed: bool) {
    let script = r#"function run([name, text, mark]) {
        ObjC.import('AppKit');
        const board = $.NSPasteboard.pasteboardWithName(name);
        board.clearContents;
        if (mark === 'true') board.setStringForType('', 'org.nspasteboard.ConcealedType');
        board.setStringForType(text, $.NSPasteboardTypeString);
    }"#;
    let status = Command::new("/usr/bin/osascript")
        .args(["-l", "JavaScript", "-e", script])
        .arg(format!("dev.keyferry.testing{}", home.display()))
        .args([text, if concealed { "true" } else { "false" }])
        .stdout(Stdio::null())
        .status()
        .unwrap();
    assert!(status.success());
}

fn pasted(home: &Path) -> String {
    let script = r#"function run([name]) {
        ObjC.import('AppKit');
        const text = $.NSPasteboard.pasteboardWithName(name).stringForType($.NSPasteboardTypeString);
        return text.isNil() ? '' : text.js;
    }"#;
    let output = Command::new("/usr/bin/osascript")
        .args(["-l", "JavaScript", "-e", script])
        .arg(format!("dev.keyferry.testing{}", home.display()))
        .output()
        .unwrap();
    String::from_utf8(output.stdout).unwrap().trim().to_owned()
}

#[test]
fn whoever_chose_chrome_gets_no_other_browser() {
    let fixture = Fixture::start("allow");
    let home = fixture.path();
    let opened = || -> Vec<String> {
        let text = fs::read_to_string(home.join("opened")).unwrap_or_default();
        text.lines().map(str::to_owned).collect()
    };
    let plain = "-b com.google.Chrome https://www.example.com/tokens";
    fixture.request(json!({"type": "SetBrowser", "browser": "chrome"}));
    let request = json!({"type": "RequestSecret", "name": "shop", "url": "https://www.example.com/tokens", "fill": {"Token name": "shop"}});

    // The extension was never added.
    let open = fixture.request(request.clone());
    assert_eq!(opened(), [plain]);
    assert_eq!(open["enter_by_hand"], json!({"Token name": "shop"}));
    assert!(open["next_step"].as_str().unwrap().contains("extension"));
    let shown = fixture.request(json!({"type": "OpenRequest"}));
    assert_eq!(shown["request"]["in_chrome"], true);
    fixture.request(json!({"type": "CancelRequest", "request_id": open["request_id"]}));

    // It said hello once and does not answer now. The waiting agent hears about it.
    fs::write(home.join("everyday-chrome"), "").unwrap();
    for _ in 0..2 {
        let before = opened().len();
        let open = fixture.request(request.clone());
        assert!(open["enter_by_hand"].is_null());
        assert!(opened()[before].ends_with("/open.html"));
        let started = Instant::now();
        let news = fixture.request(
            json!({"type": "WaitRequest", "request_id": open["request_id"], "timeout_secs": 30}),
        );
        assert!(started.elapsed() < Duration::from_secs(20));
        assert_eq!(news["enter_by_hand"], json!({"Token name": "shop"}));
        assert_eq!(opened()[before + 1..], [plain]);
        let browser = fixture.request(json!({"type": "Browser"}));
        assert_eq!(browser["connected"], false);
        // The next request asks the extension again.
        fixture.request(json!({"type": "CancelRequest", "request_id": open["request_id"]}));
    }
}

#[test]
fn a_key_copied_in_any_browser_is_offered_and_stored() {
    let fixture = Fixture::start("allow");
    let home = fixture.path();
    let key = "npm_aB3dE5gH7jK9mN2pQ4rS6tU8";
    copy(home, "wasThereBefore1234567890", false);
    let request = json!({"type": "RequestSecret", "name": "npm-shop", "url": "https://www.example.com/tokens?new", "fill": {"Token name": "shop"}, "project": "Shop"});
    let open = fixture.request(request.clone());
    assert_eq!(open["enter_by_hand"], json!({"Token name": "shop"}));
    assert!(open["next_step"].as_str().unwrap().contains("copy"));
    assert_eq!(
        fs::read_to_string(home.join("opened")).unwrap(),
        "https://www.example.com/tokens?new\n"
    );
    let shown = fixture.request(json!({"type": "OpenRequest"}));
    assert_eq!(shown["request"]["name"], "npm-shop");
    assert_eq!(shown["request"]["in_default_browser"], true);
    // The same request again opens the page again.
    let again = fixture.request(request.clone());
    assert_eq!(again["request_id"], open["request_id"]);
    let opened = || {
        fs::read_to_string(home.join("opened"))
            .unwrap()
            .lines()
            .count()
    };
    assert_eq!(opened(), 2);
    // Another one waits for its turn.
    let mut other = request.clone();
    other["name"] = json!("other");
    other["url"] = json!("https://www.example.com/other");
    let queued = fixture.request(other);
    assert!(queued["next_step"].as_str().unwrap().contains("in line"));
    assert_eq!(opened(), 2);

    // Neither ordinary text nor what a password manager copies.
    copy(home, "shop token for the build", false);
    thread::sleep(Duration::from_millis(600));
    copy(home, "Password1234567890abc", true);
    thread::sleep(Duration::from_millis(600));
    assert!(!home.join("test-approvals.log").exists());

    copy(home, key, false);
    let wait = json!({"type": "WaitRequest", "request_id": open["request_id"], "timeout_secs": 5});
    assert_eq!(fixture.request(wait)["status"], "stored");
    let asked = fixture.approvals();
    assert_eq!(asked.len(), 1);
    assert!(asked[0].contains("npm-shop") && !asked[0].contains(key));
    poll(Duration::from_secs(3), || pasted(home).is_empty());
    poll(Duration::from_secs(9), || opened() == 3);
    let next = fixture.request(json!({"type": "OpenRequest"}));
    assert_eq!(next["request"]["name"], "other");
    let cancel = json!({"type": "CancelRequest", "request_id": queued["request_id"]});
    assert_eq!(fixture.request(cancel)["status"], "cancelled");
    assert_eq!(
        fixture.request(json!({"type": "OpenRequest"}))["request"],
        Value::Null
    );
    let listed = fixture.request(json!({"type": "List"}));
    assert_eq!(listed["secrets"][0]["project"], "Shop");
    assert!(!listed.to_string().contains(key));
}

#[test]
fn full_auto_saves_a_copied_key_only_if_its_shape_is_known() {
    let fixture = Fixture::start("allow");
    let home = fixture.path();
    let on = fixture.request(json!({"type": "SetFullAuto", "on": true}));
    assert_eq!(on["full_auto"], true);
    assert!(fixture.approvals()[0].contains("full auto"));
    // Is on already, so it needs no second approval. The vault remembers it.
    fixture.request(json!({"type": "SetFullAuto", "on": true}));
    assert_eq!(fixture.approvals().len(), 1);

    let store = |name: &str, key: &str| {
        let open = fixture.request(
            json!({"type": "RequestSecret", "name": name, "url": "https://www.example.com/tokens"}),
        );
        copy(home, key, false);
        let wait =
            json!({"type": "WaitRequest", "request_id": open["request_id"], "timeout_secs": 5});
        assert_eq!(fixture.request(wait)["status"], "stored");
        fixture.approvals().len()
    };
    let known = format!("npm_{}", "aB3dE5gH7jK9".repeat(3));
    assert_eq!(store("known", &known), 1);
    assert_eq!(store("unknown", "aB3dE5gH7jK9mN2pQ4rS6tU8"), 2);

    // Turning it off needs none either.
    let off = fixture.request(json!({"type": "SetFullAuto", "on": false}));
    assert_eq!(off["full_auto"], false);
    assert_eq!(fixture.approvals().len(), 2);
}

#[test]
fn refusing_a_copied_key_keeps_the_request_open() {
    let fixture = Fixture::start("deny");
    let home = fixture.path();
    let open = fixture.request(json!({"type": "RequestSecret", "name": "npm-shop", "url": "https://www.example.com/tokens"}));
    let id = &open["request_id"];
    copy(home, "npm_aB3dE5gH7jK9mN2pQ4rS6tU8", false);
    poll(Duration::from_secs(5), || {
        home.join("test-approvals.log").exists()
    });
    let wait = json!({"type": "WaitRequest", "request_id": id, "timeout_secs": 1});
    assert_eq!(fixture.request(wait.clone())["status"], "pending");
    assert_eq!(pasted(home), "npm_aB3dE5gH7jK9mN2pQ4rS6tU8");

    // The user hands over the downloaded file in the app instead.
    let value = format!(
        "-----BEGIN {} KEY-----\nabc\n-----END {0} KEY-----",
        "PRIVATE"
    );
    let answer = json!({"type": "Answer", "request_id": id, "value": value, "file": "AuthKey_ABC123DEF4.p8"});
    assert_eq!(
        fixture.request(answer.clone()),
        json!({"stored": ["npm-shop"], "next": []})
    );
    assert!(fixture.request(answer)["error"].is_string());
    assert_eq!(
        fixture.request(json!({"type": "List"}))["secrets"][0]["note"],
        "Key ID: ABC123DEF4"
    );
}

fn names(fixture: &Fixture) -> Vec<String> {
    fixture.request(json!({"type": "List"}))["secrets"]
        .as_array()
        .unwrap()
        .iter()
        .map(|secret| secret["name"].as_str().unwrap().to_owned())
        .collect()
}

#[test]
fn the_output_of_a_command_goes_into_the_vault() {
    let fixture = Fixture::start("allow");
    let mut session = Session::start(Path::new(BINARY), fixture.path());
    let mut run = |script: &str, secrets: Value| {
        let mut reply = session.tool(
            "run_with_secrets",
            json!({"argv": ["/bin/sh", "-c", script], "store_output": {"secrets": secrets}}),
        );
        let text = reply.to_string();
        assert!(
            !text.contains("the-value") && !text.contains("aB3dE5"),
            "{text}"
        );
        reply["structuredContent"].take()
    };
    let json = r#"echo '{"key": {"secret": "the-value-1", "id": "the-value-2"}}'"#;
    let kept = run(json, json!({"one": "key.secret", "two": "key.id"}));
    assert_eq!(kept["stored"], json!(["one", "two"]), "{kept}");

    // Creates a key each time, so it asks each time, and leaves no approval behind.
    let again = "echo the-value-3; echo 'saved the-value-3' >&2";
    assert_eq!(run(again, json!({"three": ""}))["stored"], json!(["three"]));
    let kept = run(again, json!({"four": ""}));
    assert_eq!(kept["stderr"], "saved [keyferry:three]\n", "{kept}");
    let asked = fixture.approvals();
    assert_eq!(asked.len(), 3);
    assert!(asked.iter().all(|reason| reason.contains("only this time")));
    let approvals = fixture.request(json!({"type": "ListApprovals"}));
    assert_eq!(approvals, json!({"approvals": []}));

    // Not where it should be: nothing is lost, and only real names come back.
    let kept = run(
        "echo ID=1; echo KEY=the-value-5; echo aB3dE5gH7jK9mN2pQ4rS6tU8==",
        json!({"five": "TOKEN"}),
    );
    assert_eq!(kept["stored"], json!(["five"]), "{kept}");
    assert_eq!(kept["fields"], json!(["ID", "KEY"]));
    let kept = run("printf 'the-value\\377\\376'", json!({"six": ""}));
    assert_eq!(kept["stored"], json!(["six"]), "{kept}");
    assert!(kept["next_step"].as_str().unwrap().contains("Base64"));

    let kept = run("true", json!({"seven": ""}));
    let next = kept["next_step"].as_str().unwrap();
    assert!(next.contains("check with the service before"), "{next}");
    let kept = run("echo the-value-8; exit 3", json!({"eight": ""}));
    assert_eq!(kept["exit_code"], 3);
    assert_eq!(
        names(&fixture),
        ["one", "two", "three", "four", "five", "six"]
    );

    // The old kind of request must never give the output back.
    let old = json!({"type": "Run", "argv": ["/bin/echo", "x"], "cwd": fixture.path(), "env": {}, "timeout_secs": 5, "store": {"secrets": {"nine": ""}}});
    assert_eq!(fixture.request(old), json!({"error": "Invalid request"}));
}

#[test]
fn a_name_belongs_to_the_request_that_asks_for_it() {
    let fixture = Fixture::start("allow");
    let home = fixture.path();
    let mut session = Session::start(Path::new(BINARY), home);
    let ask = |name: &str, also: Value| {
        fixture.request(json!({"type": "RequestSecret", "name": name, "url": format!("https://www.example.com/{name}"), "also": also}))
    };
    let first = ask("r2-secret", json!({"r2-id": "Access Key ID"}));
    let queued = ask("later", json!({}));
    let taken = ask("r2-id", json!({}));
    assert!(
        taken["error"].as_str().unwrap().contains("same name"),
        "{taken}"
    );

    // Neither a file with many keys nor a command takes the place of the key.
    let refused = session.tool("generate_secret", json!({"name": "r2-id"}));
    assert_eq!(refused["isError"], true, "{refused}");
    let refused = session.tool(
        "run_with_secrets",
        json!({"argv": ["/bin/echo", "x"], "store_output": {"secrets": {"later": ""}}}),
    );
    assert_eq!(refused["isError"], true, "{refused}");
    assert_eq!(names(&fixture), [""; 0]);

    // A file does, and the request goes on until it has the rest.
    let mut store = |name: &str| {
        let file = home.join("key.txt");
        fs::write(&file, format!("value-of-{name}")).unwrap();
        let reply = session.tool("store_secret_file", json!({"name": name, "path": file}));
        assert_eq!(reply["structuredContent"]["stored"], name, "{reply}");
    };
    let status = |request: &Value| {
        fixture.request(
            json!({"type": "WaitRequest", "request_id": request["request_id"], "timeout_secs": 1}),
        )
    };
    store("r2-secret");
    assert_eq!(status(&first)["status"], "pending");
    store("later");
    assert_eq!(status(&queued)["stored"], json!(["later"]));
    let shown = fixture.request(json!({"type": "OpenRequest"}));
    assert_eq!(shown["request"]["name"], "r2-id");
    let cancel = json!({"type": "CancelRequest", "request_id": first["request_id"]});
    let ended = fixture.request(cancel);
    assert_eq!(ended["status"], "stored", "{ended}");
    assert_eq!(ended["stored"], json!(["r2-secret"]));
    assert_eq!(ended["missing"], json!(["r2-id"]));
    assert_eq!(status(&first)["missing"], json!(["r2-id"]));
    assert_eq!(names(&fixture), ["r2-secret", "later"]);
}

#[test]
fn secrets_go_into_env_files_without_reaching_the_caller() {
    let fixture = Fixture::start("allow");
    fixture.seed();
    let claude = fixture.path().join("home/.claude");
    fs::create_dir_all(claude.join("rules")).unwrap();
    fs::write(claude.join("rules/keyferry.md"), "rule").unwrap();
    fs::write(
        claude.join("settings.json"),
        r#"{"theme": "dark", "permissions": {"deny": ["Bash(rm:*)"]}, "model": "x"}"#,
    )
    .unwrap();
    let folder = fs::canonicalize(fixture.path()).unwrap().join("shop");
    fs::create_dir(&folder).unwrap();
    let file = folder.join(".env.local");
    let write = |path: &Path, variable: &str| {
        fixture.request(json!({"type": "WriteEnv", "path": path, "env": {variable: NAME}}))
    };

    let reply = write(&file, "TOKEN");
    assert_eq!(reply["written"], json!({"TOKEN": NAME}), "{reply}");
    assert_eq!(reply["claude_code_blocked"], true);
    assert!(!reply.to_string().contains(VALUE));
    assert_eq!(
        fs::read_to_string(&file).unwrap(),
        format!("TOKEN={VALUE}\n")
    );
    assert_eq!(
        fs::metadata(&file).unwrap().permissions().mode() & 0o777,
        0o600
    );

    fs::write(&file, "PORT=3000\nTOKEN=old\n").unwrap();
    assert_eq!(write(&file, "TOKEN")["replaced"], json!(["TOKEN"]));
    assert_eq!(
        fs::read_to_string(&file).unwrap(),
        format!("PORT=3000\nTOKEN={VALUE}\n")
    );
    // Asked every time, and the rule is there once, behind what was there.
    assert_eq!(fixture.approvals().len(), 2);
    let settings = fs::read_to_string(claude.join("settings.json")).unwrap();
    let rule = format!("Read(/{})", file.display());
    assert_eq!(settings.matches(&rule).count(), 1, "{settings}");
    let order = ["theme", "Bash(rm:*)", &rule, "model"].map(|part| settings.find(part).unwrap());
    assert!(order.is_sorted(), "{settings}");
    let history = fixture.request(json!({"type": "History", "limit": 100}));
    assert!(history.to_string().contains("written"), "{history}");

    for (path, variable) in [
        (folder.join("notes.txt"), "TOKEN"),
        (folder.join(".env.example"), "TOKEN"),
        (file.clone(), "PATH"),
        (file.clone(), "A=B"),
    ] {
        assert!(write(&path, variable)["error"].is_string(), "{variable}");
    }
    assert_eq!(fixture.approvals().len(), 2);
    assert!(!folder.join("notes.txt").exists());

    let added = fixture.request(json!({"type": "Add", "name": "openai", "value": "sk-abcdefghij0123456789", "project": " shared "}));
    assert_eq!(added, json!({"ok": true}));
    assert!(
        fixture
            .request(json!({"type": "List"}))
            .to_string()
            .contains(r#""project":"Shared""#)
    );
}

#[test]
fn a_denied_write_leaves_no_file() {
    let fixture = Fixture::start("deny");
    fixture.seed();
    let file = fixture.path().join(".env");
    let reply = fixture.request(json!({"type": "WriteEnv", "path": file, "env": {"T": NAME}}));
    assert_eq!(reply, json!({"error": "Approval denied"}));
    assert!(!file.exists());
    assert!(!fixture.path().join("home/.claude/settings.json").exists());
}

#[test]
fn an_env_file_that_git_would_commit_is_refused() {
    let fixture = Fixture::start("allow");
    fixture.seed();
    let folder = fixture.path().join("repo");
    fs::create_dir(&folder).unwrap();
    let git = |arguments: &[&str]| {
        let status = Command::new("git")
            .arg("-C")
            .arg(&folder)
            .args(arguments)
            .stdout(Stdio::null())
            .status()
            .unwrap();
        assert!(status.success());
    };
    git(&["init", "--quiet"]);
    let mut session = Session::start(Path::new(BINARY), fixture.path());
    let file = folder.join(".env");
    let write = |session: &mut Session| {
        session.tool("write_env_file", json!({"path": file, "env": {"T": NAME}}))
    };
    let reply = write(&mut session);
    assert!(reply.to_string().contains(".gitignore"), "{reply}");
    assert!(!file.exists());

    fs::write(folder.join(".gitignore"), ".env\n").unwrap();
    let reply = write(&mut session);
    assert_eq!(
        reply["structuredContent"]["written"],
        json!({"T": NAME}),
        "{reply}"
    );
    assert!(!reply.to_string().contains(VALUE));

    git(&["add", "--force", ".env"]);
    let reply = write(&mut session);
    assert!(reply.to_string().contains("tracks"), "{reply}");
}
