# What's new

The app shows the lines of every newer version before you update.

## 0.3.0

- **Keys into `.env` files.** Ask your agent to put keys into `.env.local` or `.dev.vars`. Keyferry writes the file itself, so the agent never gets a value. You confirm with Touch ID, the file must be ignored by git, and Claude Code is told not to open it. The file holds plain text afterwards, so starting a program through Keyferry is still the safer way.
- **Shared keys.** The group “Shared” is for keys that every project may use. It stands at the top of the app.

## 0.2.3

- **A new approval window.** Instead of a warning full of text, you now see at a glance which keys a command gets, from which environment, and the command itself. Touch ID works right in that window.
- **Keyferry tells you when it needs you.** If a website wants you to sign in, to confirm who you are or to click once while you are doing something else, a small note appears at the top right. “Show Page” takes you there, and it goes away by itself.
- **Keys that come as a file:** Keyferry now clicks “Download” itself, for example at Apple, and saves the file in the vault. It does so only once, because some services give out a key only once. Certificates and key stores (.cer, .p12, .mobileprovision, .jks) work, too.
- Pages that ask for a passkey or an app instead of a password, such as “Confirm access” at GitHub, are now recognized as signing in. Before, your agent tried for minutes and nobody told you.

## 0.2.2

- **Requests no longer open in another browser** when you have chosen Chrome. After an update, Chrome could go on running an old part of the extension, which did not take requests any more, and Keyferry then switched to your default browser. The extension now notices this and renews itself with the next request.
- If the extension does not answer at all, the page opens in Chrome anyway, and your agent tells you what to enter. “Open Page” in the app uses Chrome then, too.

## 0.2.1

- **Keyferry now opens by itself when you log in** and waits in the menu bar, without a window and without asking for Touch ID. So it can tell you about new versions. You can turn this off in the settings under “Startup”.

## 0.2.0

- **You can keep using Chrome while Keyferry works.** Scroll, click, change tabs, follow a link, sign in or reload: Keyferry waits while you are busy, then compares the page with what is wanted and goes on. If you change a field yourself, that stays.
- **Pages that ask something in between no longer stop everything**, such as “Choose how you will use this key” at Stripe. Your agent hears about the question and its options at once, answers it, and Keyferry goes on.
- **One click instead of a form.** Without full auto, “Create key” in Keyferry's panel does the rest: it creates the key and saves it.
- **Your agent can fill in the form itself** and leave only the last button to Keyferry, which then takes over that tab. So unusual forms work too, and your agent still never sees the key.
- **More ways to a key:** from the page's own copy button, also for keys that Keyferry does not know by their shape. Several values that belong together, such as a key ID and its secret. Just copying the key yourself saves it as well.
- **No website needed:** your agent can move the keys of a `.env` file into the vault, create random secrets, and send the output of a command straight there, without reading any of it.
- A click on “Cancel request” now asks first.
- **Keyferry looks for updates by itself** as long as the app runs, also without a window, and tells you with a notification: one click updates and restarts it. New versions also show up in the menu bar and when Keyferry is locked. Until now you only saw them in the open main window.

## 0.1.11

- **Touch ID no longer goes dead.** When another app came to the front at the same moment, macOS left the window open but no longer read your finger. Keyferry now opens it again by itself.
- Saving a key in Chrome **no longer fails with “Keyferry cannot be reached”** although Keyferry is open. That happened when your agent had asked twice, or when Chrome had loaded the extension again. A page with a new key can now always save it, and asking twice no longer opens a second tab.
- **Your agent now finds its way on its own.** It learns which fields are missing, which options the website offers and why a form was rejected, and corrects itself while the page stays open. It never sees the key.
- **Full auto goes all the way**: it presses the buttons that lead to the form, chooses between similar options, creates the key and tries again if the website rejects a value. It never deletes, pays or authorizes anything.

## 0.1.10

- Keyferry now fills in **the whole form** in Chrome: also radio buttons, menus, switches and lists of packages that a website built itself, such as on npm.
- New and optional: **full auto**. In Chrome, Keyferry then fills in the form, creates the key and saves it, and you only sign in and enter codes. It is off until you turn it on in the settings under “Browser”.
- The Chrome extension loads new versions by itself. For this one, restart Chrome once.

## 0.1.9

- Adding the extension to Chrome no longer depends on dragging a folder, which Chrome sometimes only opened as a list of files. The app now copies the path for “Load unpacked”.

## 0.1.8

- Requests now open in **your default browser**, such as Safari, Zen or Firefox, where you are already signed in. Copy the new key, and Keyferry asks whether to save it. There is nothing to set up.
- The app asks once which browser you use: your default browser, Chrome with the extension, or a separate Chrome.
- Open requests are **visible in the app and the menu bar**, with the values to enter. Open the page again, choose a downloaded key file, or cancel.
- A lost page no longer blocks your agent: when it asks again, the page opens again.
- Several agents can ask at once. Their requests wait in line.
- Keyferry retries on its own when the browser, the vault or the background service does not respond at once.
- Google Chrome is no longer required.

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
