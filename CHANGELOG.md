# What's new

The app shows the lines of every newer version before you update.

## 0.1.7

- Your agent stores keys it creates itself, for example a signing key, **straight in the vault** and deletes the file. You no longer copy anything by hand.
- Open agent sessions stay connected when Keyferry is updated or restarts. Until now they were refused until you reconnected them. Sessions that were open before this update need one last “Reconnect”.
- If the background service is not running, your agent starts it by itself.
- Installing no longer stops halfway when its output is cut off.

## 0.1.6

- Keyferry can use your **everyday Chrome**, where you are already signed in. Turn it on in the settings under “Browser” and add the extension once. Keyferry works only in the tab it opens, and copies no cookies.

## 0.1.5

- Installing and updating wait while macOS asks for your password, instead of saying that the daemon does not answer. The app tells you why macOS asks.

## 0.1.4

- Your agent can request a key from **any website**, not only from GitHub. Keyferry opens the page, fills in the form, and takes the key from the page, your clipboard or a downloaded key file.
- Apple keys (`.p8`) go straight into the vault, together with their key ID and issuer ID.
- Programs that read a key only from a file get one that exists only in memory, and only while the command runs.
- Installing also adds a rule for Claude Code and Codex, so they use Keyferry for every key, in all projects.
- Keyferry tells you about new versions at the top right, shows what changed and updates with one click.
- The download is a normal Mac installer window, and the app now lives in your Applications folder.
- The app is signed with a Developer ID, so macOS and every update can tell who it comes from.
