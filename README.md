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

### Where you are needed

<picture>
  <source media="(prefers-color-scheme: dark)" srcset="assets/windows-dark.png">
  <img src="assets/windows-light.png" width="100%" alt="On the left the approval window: Let wrangler use these 2 keys? It lists the keys with their environment, the whole command, the program and the folder, and waits for Touch ID. On the right three smaller ones: please sign in to a website, save the key you just copied, and Keyferry's panel on a page with the button Create key.">
</picture>

- **A new command** shows you which keys it gets, the environment of each and the whole command. Your finger allows it, <kbd>esc</kbd> denies it. After that, the same command in the same folder no longer asks.
- **A website waits for you,** because you have to sign in, confirm who you are or click once? If you are looking at something else, a small note at the top right tells you, on every desktop. “Show Page” takes you there. It goes away by itself when the page goes on.
- **On the page itself,** a panel says what Keyferry is doing and what it needs.

### What runs on its own

| | GitHub | Any other website: Stripe, Cloudflare, Apple … |
|---|---|---|
| Opening the page | Your agent, form filled in | Your agent. Chrome also fills in the form, in any other browser the app shows you what to enter |
| Creating the key | You click “Generate token” | In Chrome you check the form and click “Create key”, Keyferry does the rest. In any other browser you click the button on the page |
| Storing it | You copy the key and click “Save”. In Chrome it goes in on its own | You copy the key and click “Save”, or choose the downloaded key file. In Chrome it goes in on its own, and Keyferry also clicks “Download” if the key is a file |
| Using it | Your agent, by name | Your agent, by name |

**Many keys need no website at all.** Your agent moves them into the vault without reading them:

| Where the key is | What happens |
|---|---|
| In a `.env` file | Its secrets go into the vault, your agent gets their names. The file stays as it is |
| Nowhere yet, such as a JWT or webhook secret | Keyferry creates a random value |
| In the output of a command | The output goes into the vault instead of the chat |
| In a file, such as a signing key | The content goes into the vault, the file is deleted |

The page opens in [your own browser](#which-browser), where you are usually signed in already. Keyferry never sees your password, and your agent never sees the key. It only learns which fields the form has and what the website asks, so it can answer.

## Install

You need a Mac with Apple silicon and macOS 26. Any browser will do.

**[Download Keyferry](https://github.com/MikaStiebitz/keyferry/releases/latest/download/Keyferry.dmg)**, drag it into your Applications folder, open it and click “Install”. The app is signed, but Apple is still checking it. Until that is done, macOS blocks the first start: allow it under System Settings, Privacy & Security, “Open Anyway”.

**Or in one line,** without that detour:

```bash
curl -fsSL https://github.com/MikaStiebitz/keyferry/releases/latest/download/install.sh | bash
```

Then start a new agent session. That's it. Both ways start the background service and set up Claude Code and Codex, whichever they find. The app asks once whether it should open only with Touch ID, and which browser you use. `keyferry doctor` shows whether everything is running.

### Which browser?

You choose once, and can change it in the settings under “Browser”.

| | Setup | Signing in | Filling in the form | Storing the key |
|---|---|---|---|---|
| **Your default browser** (Safari, Zen, Firefox, Arc …) | None | You usually are already | You. The app shows what to enter | Copy it, click “Save” |
| **Chrome with the extension** | Add the extension once, by hand | You usually are already | Keyferry | On its own, or one click |
| **A separate Chrome** | None | Once per service | Keyferry | On its own, or one click |

- In your default browser Keyferry only opens the page. While a request is open, it notices when you copy something that looks like a key and asks whether to save it. Afterwards it empties the clipboard. Whatever password managers copy, it leaves alone.
- In your Chrome, Keyferry works only in the tab it opens for a request, in tabs opened from there, and in a tab where your agent has prepared the form. It copies no cookies, passwords or history.
- You can keep using Chrome meanwhile. Keyferry waits while you click or type, and finds its way back if the page has changed. If you change a field, that stays.
- In your own browser, other extensions, AI agents that control it and clipboard managers can see a new key. If that worries you, take the separate Chrome: it has nothing but Keyferry in it.

**Full auto** is optional and off until you turn it on in the settings under “Browser”, with Touch ID. In Chrome, Keyferry then finds its way to the form, fills it in, creates or downloads the key and saves it, and you only sign in and enter codes. If a field does not fit or the website asks something in between, your agent is told and answers.

- It creates a key only if it could set every field your agent named, and if the page has exactly one button for it. Otherwise it waits for you, as usual.
- A countdown of 3 seconds shows what it is about to create. “Stop” ends it.
- The catch: your agent chooses the rights of the key, and nobody checks them first. Commands that use the key still need your approval.
- On GitHub you still pick the repositories and click “Generate token”. In your default browser it only saves the key you copy, if Keyferry recognizes its shape.

**If something goes wrong,** Keyferry carries on. Lost the page? “Open Page” in the app or the menu bar brings it back, and so does your agent when it asks again. If the Chrome extension does not answer within 25 seconds, the page opens in Chrome without it, and you copy the key yourself. Several agents can ask at once: their requests wait in line and open one after the other.

**It works in all your projects.** The installation adds a short rule for your agents: use Keyferry for every key, never ask for one in the chat. For Claude Code it is the file `~/.claude/rules/keyferry.md`, for Codex a marked section in `~/.codex/AGENTS.md`. The rest of that file stays as it is, and `keyferry uninstall` takes both out again.

**Updates:** as long as the app runs, also just in the menu bar, it asks GitHub every few hours whether there is a new version, and tells you once with a notification. You also find it at the top right of the app and in the menu bar, with a list of what changed. One click installs it and restarts Keyferry. So that this works, macOS opens Keyferry after you log in: it then only waits in the menu bar, without a window. You can turn off both in the settings.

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
3. The agent wants to run `gh pr list`. A window shows you the whole command and waits for your finger.
4. From now on, exactly this command runs in this folder without asking.

**It works on other websites too.** Your agent opens the right page and fills in what it can. Keyferry takes the key from the page, from its copy button, from your clipboard or from the file it downloads. Certificates and key stores (`.cer`, `.p12`, `.mobileprovision`, `.jks`) go into the vault as well.

> Deploy this to Cloudflare. Get the token you need through Keyferry.

> Have Apple check my app before the release. Get the App Store Connect key through Keyferry.

> Move the keys from `.env` into Keyferry and start the dev server with them.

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

Your agent sees both. For the shop it takes the shop's Stripe key, and it takes the production key only when you name it. The approval window also says which environment a command uses.

### Keys for every project

Some keys are not tied to one project, such as the one for your AI provider. Put them into **Shared** (in the app under “Add to Project”, or with `keyferry add NAME --project Shared`). They stand at the top of the sidebar, and your agents may use them everywhere. They still ask you before a command gets one.

### Into a `.env` file

Many programs read their keys from a file. Just ask:

> Put the Stripe test key and the OpenAI key into `.env.local`.

Your agent names the variables and the secrets, Keyferry writes the file. The agent never gets the values: not when writing, not in the reply.

- You confirm with Touch ID, every time. The window shows the file and each key.
- Only `.env` files and `.dev.vars` are written, only if git ignores them, and only you can read them afterwards (mode 600).
- Other lines of the file stay.
- **The file holds plain text.** Keyferry adds a rule to the settings of Claude Code so that its tools do not open it. That is not a wall: a script your agent writes, or any other program on your Mac, can still read the file. Where it matters, let the agent start your program with `run_with_secrets` instead, which writes nothing to disk.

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

Keyferry stores nothing in plain text on disk. There are two exceptions: a key file that you download lies there for a moment, until it is in the vault, and a `.env` file that you ask it to write holds its values in plain text.

| What | How it is stored |
|---|---|
| Keys, names, projects, notes, approvals | One file, encrypted with XChaCha20-Poly1305 |
| Log of the runs | Every line encrypted on its own, values are never in it |
| The key to all of this | In the macOS keychain, released only to Keyferry |

Copying, replacing, removing and writing to a `.env` file need Touch ID every time. There is no function that shows a value or returns it to a program, not even for the app.

| Keyferry protects against | It does not protect against |
|---|---|
| Keys in the chat history, in MCP replies and in logs | A malicious command that you approve. It gets the value and can send it anywhere. |
| Keys in the output of commands, also as Base64, hex or URL-encoded | Values that a command encrypts, splits or writes to a file |
| Other programs talking to the service: only those with the same signature may | Malware running under your user account |
| | Scripts that change after you approve them. Only the program that is started is checked. |
| | Programs that read a `.env` file you had Keyferry write, your agent's scripts included |
| | Copied values while they are on the clipboard (at most 30 seconds) |

**Read the command in the approval window.** That is where you decide. All rules and known limits are in [docs/design.md](docs/design.md).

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
