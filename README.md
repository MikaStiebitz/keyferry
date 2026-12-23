<div align="center">

<img src="assets/icon.png" width="128" alt="">

# Keyferry

### Your agent stops when it needs an API key.

**Keyferry gets it going again, and it never sees the key.**

Claude Code and Codex click through a whole setup in the browser, until a token page comes up.<br>
Then it is your turn: create the key, copy it, paste it into the chat. Stop doing that by hand.

<img src="assets/problem.svg" width="100%" alt="Today your agent fills in the setup in the browser and stops at the token page: I can't handle secrets, please do this step yourself. With Keyferry you click Generate token, the token goes into the vault, and the agent carries on with only its name.">

**[Download for Mac](https://github.com/MikaStiebitz/keyferry/releases/latest/download/Keyferry.dmg)** · [Website](https://keyferry.vercel.app) · [How it works](#how-it-works) · [Security](#security)

</div>

## The vault

<div align="center">

<img src="assets/demo.gif" width="800" alt="A Stripe key is pasted. Keyferry recognizes the provider and the environment and suggests a name. An expiry date is picked in the calendar. The key lands in the Shop project under Stripe and is copied for 30 seconds.">

</div>

## How it works

<img src="assets/flow.svg" width="100%" alt="The agent only sends a name. Keyferry asks you with Touch ID, starts the command with the real value and returns the redacted output.">

If a key shows up in the output, the agent reads `[keyferry:stripe-live-shop]` instead. It never reaches the chat.

### What runs on its own

| | GitHub | Any other website: Stripe, Cloudflare, Apple … |
|---|---|---|
| Opening the page and filling in the form | Your agent | Your agent, custom menus may be left to you |
| Creating the key | You click “Generate token” | You check the form and click the button |
| Storing it | Goes into the vault on its own | One click on “Save”. A downloaded key file goes in on its own |
| Using it | Your agent, by name | Your agent, by name |

If your agent creates a key itself, for example a signing key for your app, it stores the file straight in the vault and deletes it. You copy nothing.

You sign in yourself, once per service, or not at all if you let Keyferry use [your everyday Chrome](#use-your-everyday-chrome). Keyferry never sees your password, and your agent never sees the page.

## Install

You need a Mac with Apple silicon, macOS 26 and Google Chrome.

**[Download Keyferry](https://github.com/MikaStiebitz/keyferry/releases/latest/download/Keyferry.dmg)**, drag it into your Applications folder, open it and click “Install”. The app is signed, but Apple is still checking it. Until that is done, macOS blocks the first start: allow it under System Settings, Privacy & Security, “Open Anyway”.

**Or in one line,** without that detour:

```bash
curl -fsSL https://github.com/MikaStiebitz/keyferry/releases/latest/download/install.sh | bash
```

Then start a new agent session. That's it. Both ways start the background service and set up Claude Code and Codex, whichever they find. The app asks once whether it should open only with Touch ID. `keyferry doctor` shows whether everything is running.

You do not install the Chrome extension yourself. When your agent requests a key, Keyferry opens Chrome with a profile of its own, and the extension is already in it. Your everyday Chrome stays as it is.

### Use your everyday Chrome

Keyferry's own Chrome knows none of your sign-ins, so you sign in there once per service. If you would rather use the Chrome in which you are signed in already, turn on “Use my everyday Chrome” in the app under Settings, Browser. Chrome then wants you to add the extension by hand, just once: turn on “Developer mode” on its extensions page, leave it on, and drag the folder onto it that the app shows you.

- Keyferry only works in the tab it opens for a request, and in tabs opened from there. In all other tabs it does nothing. It closes only its own tabs.
- Nothing is copied: no cookies, no passwords, no history.
- Other extensions and AI agents that control the same Chrome can see a new key while the page shows it. In Keyferry's own Chrome there are none. That is why it stays the default.
- If the extension does not answer within 25 seconds, Keyferry opens its own Chrome instead.

**It works in all your projects.** The installation adds a short rule for your agents: use Keyferry for every key, never ask for one in the chat. For Claude Code it is the file `~/.claude/rules/keyferry.md`, for Codex a marked section in `~/.codex/AGENTS.md`. The rest of that file stays as it is, and `keyferry uninstall` takes both out again.

**Updates** show up at the top right of the app, with a list of what changed. One click installs the new version and restarts Keyferry. For this the app asks GitHub once a day, which you can turn off in the settings.

**Or let your agent do it.** Send it this:

> Install Keyferry by following https://github.com/MikaStiebitz/keyferry and check it with `keyferry doctor`.

<details>
<summary>Notes for agents</summary>

1. Run the install command above. It asks no questions and needs no `sudo`.
2. Check it: `"$HOME/Library/Application Support/Keyferry/bin/keyferry" doctor`. Every line must start with ✓. If one does not, the line below it says what to do.
3. Tell the human that Keyferry is ready from the next session on. The skill and the MCP server are loaded then.

To set up only one agent: `| bash -s -- --claude` or `--codex`. For none: `--no-agents`.

</details>

<details>
<summary>Build it yourself</summary>

You need Xcode 26 and Rust (`brew install rust`).

```bash
scripts/install.sh
```

If you have an Apple certificate, the script signs with it. Without one, as with the ready-made package, the keychain asks for your password once after every update.

</details>

## Use

**Just tell your agent what you want.** A skill teaches it to use Keyferry whenever a key is needed.

> List my open pull requests. Use Keyferry to get a GitHub token with read access for that.

1. Chrome opens with the GitHub form filled in. You pick the repositories and click “Generate token”.
2. Keyferry takes the token from the page, hides it at once and puts it in the vault.
3. The agent wants to run `gh pr list`. Touch ID shows you the whole command.
4. From now on, exactly this command runs in this folder without asking.

**It works on other websites too.** Your agent opens the right page and fills in what it can. You create the key, and Keyferry takes it from the page, from your clipboard or from the downloaded file.

> Deploy this to Cloudflare. Get the token you need through Keyferry.

> Have Apple check my app before the release. Get the App Store Connect key through Keyferry.

**Some programs want a key as a file,** such as Apple's `.p8` or a service account. Keyferry gives them one that exists only in memory and only while the command runs.

**You already have a key?** <kbd>⌘</kbd><kbd>N</kbd>, paste, save. Keyferry recognizes about 45 kinds of keys by their shape and more providers by name, and suggests a name for you.

**Your agent can also set keys at other places,** for example as a secret for GitHub Actions. The value goes from the vault straight into the command:

> Set `stripe-test-shop` from Keyferry as `STRIPE_API_KEY` in the GitHub Actions secrets of this repo.

**A key can expire on an exact day.** Pick it in the calendar, or let your agent set it. After that day no command gets the key any more. For GitHub tokens the date also applies at GitHub.

> Get a GitHub token for the release work. It should expire on March 31.

**When you need a key yourself,** copy it from the key icon in the menu bar. The clipboard is empty again after 30 seconds.

### Sorted by project, provider and environment

<picture>
  <source media="(prefers-color-scheme: dark)" srcset="assets/vault-dark.png">
  <img src="assets/vault-light.png" width="100%" alt="The vault app: on the left the secrets sorted by project, with Stripe expanded to show test, staging and production; on the right a GitHub token with a copy button, approved commands and recent runs">
</picture>

When a project has several keys from one provider, they sit under one entry that you expand: development, test, staging, production. For Stripe, Keyferry reads the environment from the key itself.

Your agent sees both. For the shop it takes the shop's Stripe key, and it takes the production key only when you name it. The Touch ID prompt also says which environment a command uses.

### Appearance and app lock

Press <kbd>⌘</kbd><kbd>,</kbd> to choose light or dark and to set the color and translucency of the glass. The app lock is there too, if you said no to it at the first start: the vault then opens only with Touch ID or your Mac password, and closes by itself after a few minutes.

### Tie a project to its keys

Your agents use Keyferry everywhere. If a project should stick to its own keys, one line in `CLAUDE.md` or `AGENTS.md` is enough:

```markdown
Secrets come from Keyferry (skill `keyferry`, project “Shop”). No keys in the chat, do not read `.env`.
```

### With your password manager

| | How it works |
|---|---|
| **1Password** | Paste a reference instead of the key: `op://Vault/Item/field`. The value stays in 1Password, and Keyferry fetches it only when a command needs it. This requires the [1Password CLI](https://developer.1password.com/docs/cli/get-started/) with the app integration turned on. |
| **Apple Passwords and others** | Right-click the “Value” field, then “AutoFill” and “Passwords”. This copies the key into the vault once. Apple does not let other apps link to it permanently. |

## Security

Keyferry stores nothing in plain text on disk. Only a key file that you download lies there for a moment, until it is in the vault.

| What | How it is stored |
|---|---|
| Keys, names, projects, notes, approvals | One file, encrypted with XChaCha20-Poly1305 |
| Log of the runs | Every line encrypted on its own, values are never in it |
| The key to all of this | In the macOS keychain, released only to Keyferry |

Copying, replacing and removing need Touch ID every time. There is no function that shows a value or returns it to a program, not even for the app.

| Keyferry protects against | It does not protect against |
|---|---|
| Keys in the chat history, in MCP replies and in logs | A malicious command that you approve. It gets the value and can send it anywhere. |
| Keys in the output of commands, also as Base64, hex or URL-encoded | Values that a command encrypts, splits or writes to a file |
| Other programs talking to the service: only those with the same signature may | Malware running under your user account |
| | Scripts that change after you approve them. Only the program that is started is checked. |
| | Copied values while they are on the clipboard (at most 30 seconds) |

**Read the command in the Touch ID prompt.** That is where you decide. All rules and known limits are in [docs/design.md](docs/design.md).

## Commands

If `~/.local/bin` exists, `keyferry` is linked there. Otherwise call `~/Library/Application\ Support/Keyferry/bin/keyferry`.

| Command | Purpose |
|---|---|
| `keyferry list` | Show names and expiry dates |
| `pbpaste \| keyferry add NAME` | Add a secret from the clipboard, with `--project SHOP` right into its project |
| `keyferry copy NAME` | Copy a value for 30 seconds |
| `keyferry remove NAME` | Remove a secret |
| `keyferry approvals list` | Show the approved commands, `clear` revokes them all |
| `keyferry doctor` | Check the installation |
| `keyferry uninstall` | Remove Keyferry, the vault stays. `--delete-data` deletes it too. |

## Develop

```bash
cargo test --features testing
```

```bash
node --test 'tests/extension/*.test.mjs'
```

```bash
cargo build --features testing && node scripts/e2e.mjs
```

The last test goes the whole way: a real Chrome without a window, copies of the GitHub page and of another service, taking the key, running a command, and then searching all files and output for the plain value.

| Folder | Content |
|---|---|
| `src/` | Service, MCP server and command line (Rust) |
| `app/` | Vault app (SwiftUI) |
| `extension/` | Chrome extension that takes the key |
| `skills/keyferry/` | Instructions for agents |
| `site/` | [Website](https://keyferry.vercel.app), plain HTML |
| `docs/design.md` | Structure and security rules |

**New icon:** edit `assets/Keyferry.icon` in Icon Composer, then run

```bash
xcrun actool assets/Keyferry.icon --compile app/Resources --app-icon Keyferry --platform macosx --minimum-deployment-target 26.0 --output-partial-info-plist /dev/null
```

**Release:** write down what changed in `CHANGELOG.md`, raise the version, then run `KEYFERRY_TEAM=<team ID> scripts/release.sh`. It signs the app through Xcode, sends it to Apple for a check and publishes it. For a package without an Apple team it is `scripts/package.sh ADDRESS`.

## Contribute

Found a key that Keyferry does not recognize, or a service you miss? [Open an issue](https://github.com/MikaStiebitz/keyferry/issues), without the key itself. And if Keyferry keeps your keys out of a chat, a star helps others find it.

## License

[MIT](LICENSE). The logos come from [Simple Icons](https://simpleicons.org) (CC0). Trademarks belong to their owners, and Keyferry is not affiliated with any of them.
