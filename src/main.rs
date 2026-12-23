mod app_bridge;
mod approval;
mod audit;
mod chrome;
mod client;
mod clipboard;
mod daemon;
mod detect;
mod github;
mod keychain;
mod manager;
mod mcp;
mod native_host;
mod paths;
mod peer;
mod process;
mod protocol;
mod redact;
mod runner;
mod secret;
mod setup;
mod vault;

use std::io::{self, IsTerminal, Read, Write};

use anyhow::{Result, anyhow, ensure};
use serde_json::{Value, json};
use zeroize::Zeroizing;

const HELP: &str = "Keyferry: Secrets für KI-Agenten, ohne dass die KI sie sieht

Secrets
  keyferry list               Secrets auflisten
  keyferry add <name>         Secret anlegen, Wert kommt aus der Standardeingabe
                              (--project <name> ordnet es einem Projekt zu)
  keyferry copy <name>        Secret für 30 Sekunden in die Zwischenablage kopieren
  keyferry remove <name>      Secret entfernen

Freigaben
  keyferry approvals list     Freigegebene Befehle auflisten
  keyferry approvals clear    Alle Freigaben entziehen

Einrichtung
  keyferry doctor             Installation prüfen
  keyferry uninstall          Entfernen, der Tresor bleibt (--delete-data löscht ihn)
  keyferry --version          Version anzeigen

Für Agenten: keyferry mcp startet den MCP-Server.";

fn list(request: &str, key: &str, empty: &str) -> Result<()> {
    let reply = client::request(json!({"type": request}))?;
    let entries = reply[key]
        .as_array()
        .ok_or_else(|| anyhow!("Ungültige Daemon-Antwort"))?;
    if entries.is_empty() {
        println!("{empty}");
    } else {
        for entry in entries {
            if let Some(name) = entry["name"].as_str() {
                println!(
                    "{name}\tProjekt: {}\tAblauf: {}",
                    entry["project"].as_str().unwrap_or("keins"),
                    entry["expires_at"].as_str().unwrap_or("nie")
                );
            } else {
                let argv = entry["argv"]
                    .as_array()
                    .ok_or_else(|| anyhow!("Ungültige Daemon-Antwort"))?;
                let display = argv
                    .iter()
                    .filter_map(Value::as_str)
                    .collect::<Vec<_>>()
                    .join(" ");
                println!(
                    "{display}\tOrdner: {}",
                    approval::quote(entry["cwd"].as_str().unwrap_or("unbekannt"))
                );
            }
        }
    }
    Ok(())
}

fn add(name: &str, project: Option<&str>) -> Result<()> {
    ensure!(
        !io::stdin().is_terminal(),
        "Der Wert kommt aus der Standardeingabe, zum Beispiel: pbpaste | keyferry add {name}"
    );
    let mut value = Zeroizing::new(String::with_capacity(128 * 1024));
    io::stdin()
        .lock()
        .take(128 * 1024)
        .read_to_string(&mut value)?;
    #[derive(serde::Serialize)]
    struct Add<'a> {
        r#type: &'static str,
        name: &'a str,
        value: &'a str,
        project: Option<&'a str>,
    }
    let mut payload = Zeroizing::new(Vec::with_capacity(value.len() * 2 + 128));
    serde_json::to_writer(
        &mut *payload,
        &Add {
            r#type: "Add",
            name,
            value: &value,
            project,
        },
    )?;
    client::parse(&client::exchange(&payload)?)?;
    println!("Secret gespeichert.");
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
        .map(|arg| {
            arg.into_string()
                .map_err(|_| anyhow!("Ungültiges Argument"))
        })
        .collect::<Result<Vec<_>>>()?;
    let arguments = arguments.iter().map(String::as_str).collect::<Vec<_>>();
    match arguments.as_slice() {
        [caller, ..] if caller.starts_with(native_host::ORIGIN_SCHEME) => {
            return native_host::serve(caller);
        }
        ["daemon"] => return daemon::serve(paths::Paths::discover()?),
        ["mcp"] => return mcp::serve(),
        ["app-bridge"] => return app_bridge::serve(),
        ["setup", options @ ..] => return setup::setup(options),
        ["uninstall", options @ ..] => return setup::uninstall(options),
        ["doctor"] => {
            ensure!(setup::doctor()?, "Nicht alles ist in Ordnung");
        }
        ["add", name] => return add(name, None),
        ["add", name, "--project", project] => return add(name, Some(project)),
        ["copy", name] => {
            let reply = client::request(json!({"type": "Copy", "name": name}))?;
            println!(
                "Kopiert. Die Zwischenablage wird in {} Sekunden geleert.",
                reply["clears_in_secs"]
            );
        }
        ["list"] => return list("List", "secrets", "Keine Secrets gespeichert."),
        ["remove", name] => {
            client::request(json!({"type": "Remove", "name": name}))?;
            println!("Secret entfernt.");
        }
        ["approvals", "list"] => {
            return list("ListApprovals", "approvals", "Keine Freigaben gespeichert.");
        }
        ["approvals", "clear"] => {
            client::request(json!({"type": "ClearApprovals"}))?;
            println!("Freigaben gelöscht.");
        }
        [] | ["--help"] => {
            println!("{HELP}");
            #[cfg(feature = "testing")]
            println!("  keyferry raw-request      JSON-Anfrage aus stdin senden");
        }
        ["--version"] => println!("keyferry {}", env!("CARGO_PKG_VERSION")),
        #[cfg(feature = "testing")]
        ["raw-request"] => return raw_request(),
        _ => return Err(anyhow!("Unbekannter Aufruf. Siehe keyferry --help.")),
    }
    Ok(())
}

fn main() -> std::process::ExitCode {
    match execute() {
        Ok(()) => std::process::ExitCode::SUCCESS,
        Err(error) => {
            let _ = writeln!(io::stderr().lock(), "Keyferry: {error}");
            std::process::ExitCode::FAILURE
        }
    }
}
