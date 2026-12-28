/// Like `println!`, but a reader that has gone away, as in `keyferry setup | head`,
/// must not stop the work in the middle.
macro_rules! say {
    ($($text:tt)*) => {{
        use std::io::Write as _;
        let _ = writeln!(std::io::stdout(), $($text)*);
    }};
}

mod app_bridge;
mod approval;
mod audit;
mod browser;
mod chrome;
mod client;
mod clipboard;
mod daemon;
mod date;
mod detect;
mod envfile;
mod envwrite;
mod github;
mod keychain;
mod manager;
mod mcp;
mod memory;
mod native_host;
mod output;
mod page;
mod paths;
mod peer;
mod process;
mod protocol;
mod redact;
mod runner;
mod secret;
mod setup;
mod vault;
mod web;
mod window;

use std::io::{self, IsTerminal, Read, Write};

use anyhow::{Result, anyhow, ensure};
use serde_json::{Value, json};
use zeroize::Zeroizing;

const HELP: &str = "Keyferry: secrets for AI agents that the AI never sees

Secrets
  keyferry list               List the secrets
  keyferry add <name>         Add a secret, the value comes from standard input
                              (--project <name> puts it into a project)
  keyferry copy <name>        Copy a secret to the clipboard for 30 seconds
  keyferry remove <name>      Remove a secret

Approvals
  keyferry approvals list     List the approved commands
  keyferry approvals clear    Revoke all approvals

Setup
  keyferry doctor             Check the installation
  keyferry uninstall          Remove Keyferry, keep the vault (--delete-data deletes it)
  keyferry --version          Show the version

For agents: keyferry mcp starts the MCP server.";

fn list(request: &str, key: &str, empty: &str) -> Result<()> {
    let reply = client::request(json!({"type": request}))?;
    let entries = reply[key]
        .as_array()
        .ok_or_else(|| anyhow!("Invalid reply from the daemon"))?;
    if entries.is_empty() {
        say!("{empty}");
    } else {
        for entry in entries {
            if let Some(name) = entry["name"].as_str() {
                say!(
                    "{name}\tProject: {}\tExpires: {}",
                    entry["project"].as_str().unwrap_or("none"),
                    entry["expires_at"].as_str().unwrap_or("never")
                );
            } else {
                let argv = entry["argv"]
                    .as_array()
                    .ok_or_else(|| anyhow!("Invalid reply from the daemon"))?;
                let display = argv
                    .iter()
                    .filter_map(Value::as_str)
                    .collect::<Vec<_>>()
                    .join(" ");
                say!(
                    "{display}\tFolder: {}",
                    approval::quote(entry["cwd"].as_str().unwrap_or("unknown"))
                );
            }
        }
    }
    Ok(())
}

fn add(name: &str, project: Option<&str>) -> Result<()> {
    ensure!(
        !io::stdin().is_terminal(),
        "The value comes from standard input, for example: pbpaste | keyferry add {name}"
    );
    let mut value = Zeroizing::new(String::with_capacity(128 * 1024));
    io::stdin()
        .lock()
        .take(128 * 1024)
        .read_to_string(&mut value)?;
    client::add(&client::Add {
        name,
        value: &value,
        project,
        environment: None,
        expires_on: None,
        note: "",
        file: None,
        finish: true,
    })?;
    say!("Secret saved.");
    Ok(())
}

#[cfg(feature = "testing")]
fn raw_request() -> Result<()> {
    let mut request = Zeroizing::new(Vec::with_capacity(protocol::MAX_FRAME + 1));
    io::stdin()
        .lock()
        .take((protocol::MAX_FRAME + 1) as u64)
        .read_to_end(&mut request)?;
    let reply = client::exchange(&request)?;
    let mut stdout = io::stdout().lock();
    stdout.write_all(&reply)?;
    stdout.write_all(b"\n")?;
    Ok(())
}

fn execute() -> Result<()> {
    let arguments = std::env::args_os()
        .skip(1)
        .map(|arg| arg.into_string().map_err(|_| anyhow!("Invalid argument")))
        .collect::<Result<Vec<_>>>()?;
    let arguments = arguments.iter().map(String::as_str).collect::<Vec<_>>();
    match arguments.as_slice() {
        [caller, ..] if caller.starts_with(native_host::ORIGIN_SCHEME) => {
            return native_host::serve(caller);
        }
        ["daemon"] => {
            let paths = paths::Paths::discover()?;
            window::beside(move || std::process::exit(i32::from(!succeeded(daemon::serve(paths)))));
        }
        #[cfg(feature = "testing")]
        ["show-window", kind] => approval::preview(kind),
        ["mcp"] => return mcp::serve(),
        ["relay"] => return client::relay(),
        ["app-bridge"] => return app_bridge::serve(),
        ["setup", options @ ..] => return setup::setup(options),
        ["uninstall", options @ ..] => return setup::uninstall(options),
        ["doctor"] => {
            ensure!(setup::doctor()?, "Not everything is in order");
        }
        ["add", name] => return add(name, None),
        ["add", name, "--project", project] => return add(name, Some(project)),
        ["copy", name] => {
            let reply = client::request(json!({"type": "Copy", "name": name}))?;
            say!(
                "Copied. The clipboard will be cleared in {} seconds.",
                reply["clears_in_secs"]
            );
        }
        ["list"] => return list("List", "secrets", "No secrets stored."),
        ["remove", name] => {
            client::request(json!({"type": "Remove", "name": name}))?;
            say!("Secret removed.");
        }
        ["approvals", "list"] => {
            return list("ListApprovals", "approvals", "No approvals stored.");
        }
        ["approvals", "clear"] => {
            client::request(json!({"type": "ClearApprovals"}))?;
            say!("Approvals revoked.");
        }
        [] | ["--help"] => {
            say!("{HELP}");
            #[cfg(feature = "testing")]
            say!("  keyferry raw-request      Send a JSON request from stdin");
        }
        ["--version"] => say!("keyferry {}", env!("CARGO_PKG_VERSION")),
        #[cfg(feature = "testing")]
        ["raw-request"] => return raw_request(),
        _ => return Err(anyhow!("Unknown command. See keyferry --help.")),
    }
    Ok(())
}

fn succeeded(result: Result<()>) -> bool {
    if let Err(error) = &result {
        let _ = writeln!(io::stderr().lock(), "Keyferry: {error}");
    }
    result.is_ok()
}

fn main() -> std::process::ExitCode {
    std::process::ExitCode::from(u8::from(!succeeded(execute())))
}
