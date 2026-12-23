# Keyferry: design

## Goal

An AI can request keys from GitHub and any other website, store them under a name and use them for commands, without the value ending up in the transcript, in MCP replies, in logs or in plain text on disk. The human has the same vault as a Mac app: add, copy, replace, revoke approvals.

**What it protects against:** accidental leaks. The AI may propose any command that uses a secret, and the human approves every new command with Touch ID. An approved malicious command can send the value anywhere. This design does not protect against that.

**Not included:** creating keys without a human, rotation, team features, `.env` export.

## Approaches

| Approach | Assessment |
|---|---|
| Any command, with approval (chosen) | Works with every CLI right away. Does not protect against an approved malicious command. |
| Fixed targets only, such as `api.github.com` | Holds even against a manipulated AI, but needs separate work for each service. |
| Writing to a `.env` file | Rejected: the AI can read the file. |
| The AI drives the page itself | Rejected: it would see the key. It names the page and the form fields, the extension fills them in, and the human clicks. |

Instead of four separate programs there is one signed program with several modes. That keeps checking the peer simple.

## Parts

One signed Rust program, `keyferry`:

| Mode | Job |
|---|---|
| `daemon` | LaunchAgent. Vault, approvals, starting Chrome, running commands. Unix socket. |
| `mcp` | MCP server over stdio. Passes requests on to the daemon. |
| `app-bridge` | Started by the vault app. JSON lines over stdio, allowed requests only. |
| Native host | Started by Chrome (first argument `chrome-extension://…`). Passes messages from the extension on to the daemon. |
| `setup`, `uninstall`, `doctor`, `list`, `add`, `copy`, `remove`, `approvals` | For the human. |

In addition:

- a Chrome extension (Manifest V3), loaded only into Keyferry's own Chrome profile, and idle on every page unless a request is open
- a SwiftUI app with a menu bar menu
- a skill that tells agents when and how to use Keyferry

## Rules that always hold

1. **No message type of the daemon ever returns a secret value**, to anyone, including the app. Values only flow in (extension, app, `keyferry add`), into the environment of an approved child process and, after Touch ID, to the clipboard.
2. The daemon only talks to processes that carry its own code signature (the audit token of the socket is checked against its own designated requirement).
3. A token is only accepted if the parent process of the native host is exactly the Chrome that the daemon started, and a request is open.
4. Error messages, logs and `Debug` output never contain values.
5. When in doubt, refuse.

## Requesting a token

If the human closes the window, the request counts as cancelled.

1. The MCP tool `request_github_token` takes a name, permissions, a lifetime (1 to 366 days, 30 by default, or an exact last day) and optionally a description and an owner.
2. The daemon creates a request with a random ID (valid for 15 minutes, only one at a time) and starts Chrome with its own profile and `--remote-debugging-pipe`. Through this private pipe it loads the extension and opens `https://github.com/settings/personal-access-tokens/new?...`.
3. The human signs in, picks the repositories and clicks “Generate token”.
4. The content script sees the token through a MutationObserver, hides it everywhere in the DOM at once and sends it through the service worker to the native host and the daemon.
5. The daemon stores it encrypted and confirms. The page shows a success message, and Chrome closes shortly after.
6. If storing fails or the daemon does not answer, the token stays hidden. The human can try again or show it.

## Requesting a key from any other website

`request_secret` takes a name, an `https://` address, form fields (visible label and value) and optionally a project, an environment and a last day.

- **Nothing goes back to the AI.** It learns only whether the key was stored. It does not see the page, not even error messages.
- **Filling in** happens only on the exact host of the request, each field once, never passwords or files. Nothing is submitted. Fields that were not found are listed for the human.
- **The human picks the key,** with a real click in the panel (scripts on the page cannot click it, it sits in a closed shadow root): a key recognized on the page by its shape, or what was copied last. If that does not look like a key, the panel asks again. The page does not notice that the clipboard is read, and it is emptied afterwards.
- **Downloads** of this Chrome go into a folder with mode 0700. If a request is open and the file is a key (private key or a known shape), it goes into the vault and is deleted. Everything else moves on to the Downloads folder. This is the one moment a key lies on the disk in plain text, because Chrome writes it there: about 50 milliseconds.
- **Apple:** the key ID comes from the file name, the issuer ID from the page. Neither is secret, both go into the note.

A GitHub request accepts values only from `https://github.com`, whatever page is open.

## Running a command

1. The MCP tool `run_with_secrets` takes `argv` as a list, a working directory, a mapping from environment variables to secret names, and a timeout.
2. The approval key is a hash over the secret IDs, variable names, resolved program path, SHA-256 of the program, `argv` and working directory. Unknown: Touch ID with the full command shown. Confirmed: remembered until the secret is removed or the approval is revoked. An open prompt only holds up new commands. If the caller is gone, nothing is asked and nothing is started.
3. The daemon starts the process itself, without a shell, with a minimal environment and its own process group.
4. The output is fully redacted before it is shortened: all stored values raw, as Base64 (all three alignments, also URL-safe), hex, URL-encoded and JSON-escaped (each in the spellings of common libraries). PEM blocks are recognized line by line, passwords in connection URLs also on their own. If the output ends in the middle of a secret, its beginning is hidden.
5. For programs that read a key only from a file, `as_files` gives a variable the path of a file instead. It lies on a drive in memory (mode 0700, 512 KiB) that is removed when the command ends. The approval distinguishes both ways.
6. Unknown secrets are recognized as well (`detect.rs`): about 45 provider patterns, private keys, and random values assigned to a telling name such as `API_KEY`.

## Your own secrets

- **Adding** needs no approval: something only flows in. The daemon recognizes the provider from the value.
- **Copying, replacing and removing** need Touch ID every time. Replacing keeps the approvals valid.
- **Clipboard:** the daemon writes to it itself, marked as confidential and without Universal Clipboard, and clears it after 30 seconds if it has not changed.

## Projects and environments

A secret belongs to at most one project and has at most one environment (development, test, staging, production). The agent also sees the name, project, environment and note. Changing them needs no approval: the value and the approvals are not affected. The environment does not stop a command, but the Touch ID prompt shows it.

The app suggests the environment from the kind and the name of the key. Several keys of one provider in the same project sit under one entry in the sidebar.

## Rule for the agents

Setup writes a short rule that applies to all projects: `~/.claude/rules/keyferry.md` and, between two marker lines, a section in `~/.codex/AGENTS.md`. Only this section is ever changed. Uninstalling removes both.

## Updates

The app asks the GitHub API once a day for newer releases, without any data about the user, and shows their changes. Only a click downloads anything. The app accepts the download if the checksum fits, the version is the announced one and the signature belongs to the developer who signed the running copy.

## App lock

Optional, in the settings. It hides names and history from someone sitting at the unlocked Mac, and opens with Touch ID or the Mac password. It takes effect after an adjustable time without focus, when the screen is locked and when the Mac sleeps. It does not protect the values: the daemon asks for Touch ID regardless, and programs under the same user can change the setting.

## Password managers

A value that starts with `op://` is a reference to 1Password. The vault then holds only the reference, encrypted like a value, and `List` names only the source.

- The daemon calls `op read`, once as a test when the secret is added, and then for every approved command and every copy. It first checks that `op` is signed by 1Password.
- Whether the human has to unlock for this is up to 1Password. Approval by Keyferry always comes first.
- The fetched value lives in memory only for that call. Redaction knows it there too. It does not know the values of other linked secrets, only their usual shape.
- Apple offers no interface for the Passwords app. The only option there is the one-time AutoFill by macOS.

## Vault

One file, XChaCha20-Poly1305, a random nonce for every write, replaced atomically, mode 0600. It holds secrets, metadata and approvals. The master key is in the macOS keychain. If the key is missing although a vault file exists, the daemon does not create a new vault but reports an error.

The log (`audit.log`) holds the time, event, secret name, program and a hash of the arguments. Every line is encrypted on its own with the same key.

## Known limits

- For up to 30 seconds, any program of the same user can read copied values from the clipboard, including an agent. An agent can also start a copy itself; without Touch ID nothing happens then.
- Processes of the same user can partly read the environment of running child processes.
- Commands can write values to files or change them so that redaction does not recognize them.
- Scripts called by an approved command can change after the approval; only the program itself is checked.
- While the token is on the page for a fraction of a second, a program with screen access could see it.
