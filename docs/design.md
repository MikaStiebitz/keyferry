# Keyferry: design

## Goal

An AI can request keys from GitHub and any other website, store them under a name and use them for commands, without the value ending up in the transcript, in MCP replies, in logs or in plain text on disk. The human has the same vault as a Mac app: add, copy, replace, revoke approvals.

**What it protects against:** accidental leaks. The AI may propose any command that uses a secret, and the human approves every new command with Touch ID. An approved malicious command can send the value anywhere. This design does not protect against that.

**Not included:** rotation, team features.

## Approaches

| Approach | Assessment |
|---|---|
| Any command, with approval (chosen) | Works with every CLI right away. Does not protect against an approved malicious command. |
| Fixed targets only, such as `api.github.com` | Holds even against a manipulated AI, but needs separate work for each service. |
| Writing to a `.env` file | Offered for programs that read only from a file, not as the normal way: see “Into a `.env` file”. |
| The AI drives the page itself | Rejected: it would see the key. It names the page and the form fields, the extension fills them in, and the human clicks (unless they turned on full auto). |

Instead of four separate programs there is one signed program with several modes. That keeps checking the peer simple.

## Parts

One signed Rust program, `keyferry`:

| Mode | Job |
|---|---|
| `daemon` | LaunchAgent. Vault, approvals, opening the browser, running commands. Unix socket. |
| `mcp` | MCP server over stdio. Passes requests on to the daemon. |
| `app-bridge` | Started by the vault app. JSON lines over stdio, allowed requests only. |
| Native host | Started by Chrome (first argument `chrome-extension://…`). Passes messages from the extension on to the daemon. |
| `setup`, `uninstall`, `doctor`, `list`, `add`, `copy`, `remove`, `approvals` | For the human. |

In addition:

- a Chrome extension (Manifest V3), loaded into Keyferry's own Chrome profile, or added by the user to their own Chrome, and idle on every page unless a request is open
- a SwiftUI app with a menu bar menu, which macOS opens after the login without a window
- a skill that tells agents when and how to use Keyferry

## Rules that always hold

1. **No message type of the daemon ever returns a secret value**, to anyone, including the app. Values only flow in (extension, app, `keyferry add`), into the environment of an approved child process and, after Touch ID, to the clipboard or into a `.env` file.
2. The daemon only talks to processes that carry its own code signature (the audit token of the socket is checked against its own designated requirement).
3. From a browser extension, a token is only accepted if the parent process of the native host is exactly the Chrome that has the request, and a request is open. That is the Chrome that the daemon started or, if the user turned it on, the genuine Google Chrome (checked by its signature) that took the request.
4. Error messages, logs and `Debug` output never contain values.
5. When in doubt, refuse.

An update replaces the program while agent sessions are open. macOS then no longer counts their old MCP servers as genuine, and rule 2 refuses them. So an MCP server that finds another program at its own path starts that one (`keyferry relay`) for each request. The relay passes on only the kinds of requests that agents have anyway.

## Secrets without a website

Four tools take a value from where it already is. All of them return names only.

- **`store_secret_file`** takes a secret that an agent has created itself, or a downloaded key. The MCP server reads the file, with the rights of the session, never the daemon: a regular file of the user, no link, at most 64 KiB of text. It deletes the file only after the vault has confirmed the value, and only if the file is still the same. If a request of the same name is open, the file finishes it, with the project, environment and last day of the request.
- **`import_env_file`** reads a `.env` file in the same way and stores the variables that look like a secret: a known shape, or a telling name with a value that is no placeholder. Without a known shape, variables that end up in a browser anyway (`NEXT_PUBLIC_` and the like) are left out. The file is not changed.
- **`generate_secret`** creates a random value from the system's random source.
- **`store_output`** of `run_with_secrets` puts the standard output of a command into the vault instead of returning it. The names are checked before the command starts. If the value is not where the agent said, all of the output is stored under the first name, because many services show a key only once, and the agent gets the names of the fields. If the command fails, nothing is stored and the output is not shown. The Touch ID prompt says that the output is stored, and the approval counts only for that.

An agent could read the same file or run the same command itself. These tools do not stop it. They give it a way that keeps the value out of the transcript.

## Into a `.env` file

`write_env_file` takes the absolute path of a file and variables with the names of secrets. The daemon writes the file, so the agent's processes never get a value.

- Only `.env`, `.env.*`, `*.env` and `.dev.vars` are written, never an example or template file, never a link or a file of another user. So this tool cannot overwrite anything else.
- Touch ID every time. The window names the file and every secret with its environment.
- Lines of other variables stay. The new file replaces the old one in one step, mode 0600. Values stand in quotes that the usual readers take literally, and the daemon reads the result back before it writes it.
- The MCP server refuses a file that git tracks or does not ignore. This guards against mistakes, not against an agent that wants to get around it.
- **The limit:** the file is plain text, and whoever may read the user's files can read it. If Claude Code is set up with Keyferry, the daemon adds `Read(//path)` to the deny rules in its settings. That stops its file tools and the shell commands it recognizes, not a script or another program. Codex has only the rule in words. The rule stays after uninstalling, because the file still holds its values.

A program that gets its secrets through `run_with_secrets` needs no such file, and that stays the better way.

## Requesting a token

Requests open in one of three places (`browser.rs`). The user chooses: the default browser, their Chrome with the extension, or Keyferry's own Chrome. The steps here describe the own Chrome, where closing the window cancels the request. The next sections describe the other two.

1. The MCP tool `request_github_token` takes a name, permissions, a lifetime (1 to 366 days, 30 by default, or an exact last day) and optionally a description and an owner.
2. The daemon creates a request with a random ID (valid for 15 minutes, and for at least 5 more whenever the agent waits for it or, for up to an hour, the user has the page in front of them) and starts Chrome with its own profile and `--remote-debugging-pipe`. Through this private pipe it loads the extension and opens `https://github.com/settings/personal-access-tokens/new?...`.
3. The human signs in, picks the repositories and clicks “Generate token”.
4. The content script sees the token through a MutationObserver, hides it everywhere in the DOM at once and sends it through the service worker to the native host and the daemon.
5. The daemon stores it encrypted and confirms. The page shows a success message, and Chrome closes shortly after.
6. If storing fails or the daemon does not answer, the token stays hidden. The human can try again or show it.

## Requesting a key from any other website

`request_secret` takes a name, an `https://` address, form fields (visible label and value) and optionally a project, an environment and a last day.

- **The AI never gets a key, only a report about the form.** While the request is open, it learns the address without its query, the names and options of fields, the labels of buttons and the error messages of the form. Without that it could not correct a wrong field. What is in a field is never sent, and once the key was asked for, only the state is, unless the form came back with an error. The daemon shortens every text and cuts out whatever could be a key. About other websites, such as a sign-in page, the AI learns only their host. The names can include those of the user's own projects or organizations.
- **The report comes early.** If the page asks something that only the agent can answer, the waiting agent hears about it at once, not when the time is up.
- **The report is data.** A website writes these texts and could try to give orders in them. The reply says so, and what an agent can do with them is small: change `fill`, `press`, `take` and `also` of its own request.
- **Filling in** happens only on the exact host of the request, never passwords or files. Every pass compares what the page shows with what was asked for and does the next step, so it does not matter if the page draws itself again. While the human clicks or types, Keyferry waits, and a field that they set to something else stays that way. Only the field that they really used counts, not one that the page sets back in the same moment. It covers inputs, menus, radio buttons, cards to choose from, switches and lists of checkboxes, also those a website built itself. A field is found by its label, or by the heading above it. If a name fits several fields that offer the value, none is set, and the agent is told their names. An option is taken if it is the only one with the same words, unless it adds one that changes the meaning, such as “all”, “write” or “no”. Plain menu commands are never used, only options. Nothing is submitted without a yes: the switch for full auto, or a click on “Create key”.
- **“Create key”** in the panel lets Keyferry do the rest of this one request, by the rules of full auto. Only a real click counts: scripts on the page cannot click it, it sits in a closed shadow root. The click is for what the human saw. If the agent changes the request afterwards, the countdown says so and takes 10 seconds. “Stop” counts in every tab and after loading the page again, until the next click.
- **Taking the key,** once it was created: from the page, by its shape or by the label the agent named (`take`, and `also` for up to five values next to it), or from the page's own copy button. For the latter, a small script in the page passes what the page wants to copy to the extension, and if Keyferry takes it, it never reaches the clipboard. A page can notice this script. It learns nothing from it, since the key is its own.
- **What was there before is not the new key.** Before a button is pressed, the extension remembers the keys on the page as 32-bit fingerprints until the request ends. So it also recognizes them after the page loads again. A value is taken only when the page has shown the same ones for a moment. A single value without a known shape is not taken if its label says that it is something else, such as an ID, or does not fit `take`. On another website than the one of the request, nothing is taken without asking.
- **A key that comes as a file.** The extension clicks a download button if the agent named it, if the page says that the file is the key, or if a key was just made and none appears. There must be exactly one such button. Each is clicked once per version of a request, noted before the click, because some services give out a file only once. While a file is on its way, nothing else on the page is taken for the key.
- **Signing in** is recognized by fields for passwords and codes, and by titles such as “Confirm access”, because passkeys need no field.
- **Some of several values** (`also`) may be missing on the page. The key itself is then stored after 4 seconds, and the request goes on for the rest, under their own names.
- **Copying by hand** works too. If the key was just created and what was copied looks like one, it is saved, otherwise the panel asks. The clipboard is emptied afterwards.
- **A tab that the agent has prepared** (`prepared`): the agent fills in the form with its own browser tools and leaves the last button to Keyferry. The extension takes over the tab of the user's Chrome that fits the address best, on the same host and with the beginning of the path in common, and closes it after storing, but not if the request is cancelled. It does so only while this request is open. If that page was loaded again, the form is empty: nothing is pressed, and the agent hears about it. An agent that controls this browser could read the page with the key anyway; Keyferry hides the key as soon as it has it.
- **Downloads** of this Chrome go into a folder with mode 0700. If a request is open and the file is a key (private key or a known shape), it goes into the vault and is deleted. Everything else moves on to the Downloads folder. This is the one moment a key lies on the disk in plain text, because Chrome writes it there: about 50 milliseconds.
- **Apple:** the key ID comes from the file name, the issuer ID from the page. Neither is secret, both go into the note.

## Full auto

Off by default. The switch lives inside the encrypted vault, because there no other program can change it, and turning it on needs Touch ID. An agent could start the bridge of the app, but not confirm this.

1. It applies in Chrome. The extension creates the key only when every field is set and still holds the value, or was changed by the human.
2. The extension finds the button itself: exactly one visible button that names both an act of creating and a key. “Create” alone is enough on a page whose address or heading is about keys, or if it is the last button that the agent named. If a window lies on top, only its buttons count. If there are several, the agent can name one of them.
3. The agent can name buttons on the way to the form (`press`, at most eight). The extension presses one only on the website of the request, if exactly one has that label, and if the label is about creating, keys or going on, such as “Next”. Links must lead to the same website. Labels such as “Delete”, “Revoke”, “Buy”, “Authorize” or “Show” are never pressed, whoever names them, and nothing next to a payment form is.
4. A countdown of 3 seconds shows the values, with “Stop”. After that the button is pressed once, even if the page loads again. A button such as “Create token” that may also just open the form is pressed again only after it has turned out to do that. If the website rejects the form, the agent can correct it, and the button may be pressed again, at most three times per request.
5. The key is stored without a click if exactly one key appears that was not on the page before, by its shape, by its label or through a copy button that was not there before. If there are several, the agent gets their labels and names one. Otherwise the panel asks.
6. In the default browser, a copied key is stored without asking if its shape is known.

What is weaker: nobody looks at the rights that the agent asked for. Running commands still needs approval, so an agent cannot use a new key unseen.

A GitHub request accepts values only from `https://github.com`, whatever page is open.

## Any browser

The default, because it needs no setup and the user is signed in there. Nothing in this browser talks to Keyferry, so the user copies the key.

1. The daemon opens the address with `/usr/bin/open`. If macOS refuses, it tries twice more.
2. While the request is open, the daemon looks at the change count of the clipboard four times a second. The count reveals nothing. Only when it has changed does the daemon read the text, and only if it is not marked as concealed, as password managers do.
3. If the text looks like a key (for GitHub: like a GitHub token), a small window asks whether to save it. It names the secret and the length, never the value. Without this click nothing is stored, and what was read is dropped.
4. After storing, the clipboard is emptied, unless something else was copied in the meantime.
5. The app shows the open request with the values to enter, and takes a downloaded key file.

What is weaker than in the other two: the form is not filled in, and clipboard managers may keep the key.

## When something goes wrong

- **The human wanders off:** a link, another tab, a sign-in that ends on the start page. Once the page has been quiet for a moment, Keyferry goes back to the address of the request, up to three times. Pages that Keyferry's own clicks lead to are not mistaken for this.
- **A click lands on “Cancel request”:** the panel asks first, and goes on by itself after 8 seconds without an answer.
- **The page is in the background and gets no further:** Chrome slows such pages down, so after a while its tab is brought to the front.
- **The page is gone:** the same request again (same name) brings it to the front, or opens it again, and keeps its ID. If the agent only corrects the request, the open page takes over the change, without a second tab. The agent is told so in `next_step` and with every `pending`.
- **Several agents at once:** up to eight more requests wait in line. The next one opens when the open one ends.
- **The extension does not answer** within 25 seconds: the page opens in the same Chrome without it, the waiting agent is told, and the user copies the key. The next request asks the extension again. If Keyferry's own Chrome cannot be started twice in a row, the default browser opens.
- **The approval window loses the focus** to another app: macOS then no longer reads the sensor for it. Keyferry brings it back, up to three times, and not while the user types or clicks. This never counts as an answer.
- **Chrome loads the extension again** while a page is open: the extension connects the open tabs of the request again.
- **Keyferry is being updated** while a page saves a key: the extension and its helper try again for a while.
- **The daemon restarts** while an agent waits: waiting and listing are asked again, up to twice. Nothing else is repeated on its own.
- **The vault cannot be written:** three attempts, because a service shows a new key only once.
- **The user changes the browser** while a request is open: the request moves there.

## The user's Chrome

Chrome does not allow remote control of the profile that people browse with, and Keyferry does not try. Copying cookies out of it is no option either: that is what malware does, and many services end such a session. So the user adds the same extension there by hand, after choosing this in the app.

1. Choosing it writes the native host manifest into the folder of the user's Chrome. Choosing something else or uninstalling deletes it.
2. The extension says hello. From then on, a request opens `open.html` of the extension with `/usr/bin/open`. That page claims the request, once, and its tab goes to the address of the request. So the extension knows its tab, and the daemon knows the process.
3. The service worker answers only this tab, tabs opened from there, and a tab that the agent has prepared. Every other page hears that no request is open, without the daemon being asked.
4. Closing the last of these tabs, or quitting Chrome, cancels the request. After storing, only these tabs are closed.
5. Downloads land in the user's Downloads folder. The extension passes on only the path of a finished download that came from one of the request's pages. The native host takes it if it is a key and at most two minutes old, and then deletes it. Certificates, profiles and key stores are recognized by the ending of the file and stored in Base64 if they are no text.
6. The extension runs from the folder that Keyferry installs. After an update, the extension loads itself again. Chrome alone does not see to that: started again, it reads the new manifest, but goes on running the old service worker from its own store. So `background.js` carries its version itself (`VERSION`), and `open.html`, which always comes from the folder, compares it with the manifest there. If they differ, it loads the extension again, at most every two minutes, and the new version goes on in a tab that was opened for this.
7. If nobody claims the request within 25 seconds, its address opens in this Chrome as in any other browser. Another browser never opens: the user chose this one and is signed in there.

What is weaker than in Keyferry's own Chrome: other extensions, and AI agents that control this browser, can read a page that shows a new key.

## Running a command

1. The MCP tool `run_with_secrets` takes `argv` as a list, a working directory, a mapping from environment variables to secret names, and a timeout.
2. The approval key is a hash over the secret IDs, variable names, resolved program path, SHA-256 of the program, `argv` and working directory. Unknown: A window with the full command, and Touch ID. Confirmed: remembered until the secret is removed or the approval is revoked. An open prompt only holds up new commands. If the caller is gone, nothing is asked and nothing is started.
3. The daemon starts the process itself, without a shell, with a minimal environment and its own process group.
4. The output is fully redacted before it is shortened: all stored values raw, as Base64 (all three alignments, also URL-safe), hex, URL-encoded and JSON-escaped (each in the spellings of common libraries). PEM blocks are recognized line by line, passwords in connection URLs also on their own. If the output ends in the middle of a secret, its beginning is hidden.
5. For programs that read a key only from a file, `as_files` gives a variable the path of a file instead. It lies on a drive in memory (mode 0700, 512 KiB) that is removed when the command ends. The approval distinguishes both ways.
6. Unknown secrets are recognized as well (`detect.rs`): about 45 provider patterns, private keys, and random values assigned to a telling name such as `API_KEY`.

## Windows of the daemon

The daemon draws the approval window itself, with AppKit in its main thread, while its work runs in other threads. No other program is involved, so none can change what the window says or answer for the user. AppKit starts only with the first window.

- **Approval:** the secrets with their environment, the whole command, program and folder. Invisible characters are made visible, a long command can be scrolled, and more than 4000 characters are denied unseen. Touch ID is part of the window (`LAAuthenticationView`), the password is asked in the window of macOS. No button of our own ever grants anything: Return does nothing, Escape denies.
- **Notes:** if the page of a request waits for the user (sign in, one click, key not seen) and they are not looking at it, a small window at the top right says so. It does not take the keyboard. It names the website and the secret, both known from the request, and no text of the page.
- The command line (`keyferry uninstall --delete-data`) has no such window and uses the one of macOS.

## Your own secrets

- **Adding** needs no approval: something only flows in. The daemon recognizes the provider from the value.
- **Copying, replacing and removing** need Touch ID every time. Replacing keeps the approvals valid.
- **Clipboard:** the daemon writes to it itself, marked as confidential and without Universal Clipboard, and clears it after 30 seconds if it has not changed.

## Projects and environments

A secret belongs to at most one project and has at most one environment (development, test, staging, production). The project `Shared` is for keys that serve every project: the app lists it first, and the skill tells agents they may use it anywhere. It changes nothing about approvals. The agent also sees the name, project, environment and note. Changing them needs no approval: the value and the approvals are not affected. The environment does not stop a command, but the approval window shows it.

The app suggests the environment from the kind and the name of the key. Several keys of one provider in the same project sit under one entry in the sidebar.

## Rule for the agents

Setup writes a short rule that applies to all projects: `~/.claude/rules/keyferry.md` and, between two marker lines, a section in `~/.codex/AGENTS.md`. Only this section is ever changed. Uninstalling removes both.

## Updates

As long as the app runs, it asks the GitHub API every few hours for newer releases, without any data about the user, and shows their changes, once per version also as a notification. The daemon itself makes no network connection. Only a click downloads anything. The app accepts the download if the checksum fits, the version is the announced one and the signature belongs to the developer who signed the running copy.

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
