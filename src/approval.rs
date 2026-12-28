use std::{
    sync::{LazyLock, Mutex, mpsc},
    thread,
    time::{Duration, Instant},
};

use block2::RcBlock;
use objc2::{rc::autoreleasepool, runtime::Bool};
use objc2_foundation::{NSError, NSString};
use objc2_local_authentication::{LAContext, LAPolicy};
use regex::Regex;

use crate::window::{self, Content, Event, Item, Window};

const TIMEOUT: Duration = Duration::from_secs(120);
const QUESTION_TIMEOUT: Duration = Duration::from_secs(600);
static INVISIBLE: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(r"[\p{Default_Ignorable_Code_Point}\p{Bidi_Control}\p{Zl}\p{Zp}]").unwrap()
});

// Unlike NSWorkspace, these do not need a run loop on the main thread.
#[link(name = "ApplicationServices", kind = "framework")]
unsafe extern "C" {
    fn GetFrontProcess(serial: *mut [u32; 2]) -> i16;
    fn GetProcessPID(serial: *const [u32; 2], pid: *mut libc::pid_t) -> i32;
    fn CGEventSourceSecondsSinceLastEventType(state: i32, event: u32) -> f64;
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub enum ApprovalResult {
    Granted,
    Denied,
}

/// What the user is asked to allow.
#[derive(Clone, Default)]
pub struct Question {
    /// One sentence that says everything.
    pub reason: String,
    /// The short version for the window of macOS that asks for the password. It
    /// begins in the middle of a sentence.
    pub short: String,
    /// What the window shows. Its buttons are always the same.
    pub content: Content,
}

impl Question {
    pub fn new(title: &str, note: &str, reason: &str) -> Self {
        Self {
            reason: reason.into(),
            short: reason.into(),
            content: Content {
                title: title.into(),
                text: note.into(),
                ..Content::default()
            },
        }
    }

    pub fn about(mut self, item: Item) -> Self {
        self.content.items.push(item);
        self
    }
}

pub trait Approver: Send + Sync {
    fn approve(&self, question: &Question) -> ApprovalResult;

    fn approve_run(
        &self,
        question: &Question,
        _redactor: &crate::redact::Redactor,
    ) -> ApprovalResult {
        self.approve(question)
    }

    /// A question without Touch ID. Gives nothing away, only takes something in.
    fn ask(&self, title: &str, message: &str, yes: &str, no: &str) -> bool;

    /// Shows this note until there is another one or none, unless the user closes it.
    /// Says whether they want to go there.
    fn note(&self, note: Option<Note>) -> bool;
}

/// Something that waits for the user.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Note {
    pub title: String,
    pub text: String,
    /// Where it leads to. Without it, the note goes away by itself.
    pub button: Option<&'static str>,
}

struct LocalApproval {
    prompt: Mutex<()>,
    note: Mutex<Option<(Note, Option<Window>, Instant)>>,
}

const LONGEST: usize = 4000;
const NOTE_TIME: Duration = Duration::from_secs(12);
const USE_PASSWORD: &str = "Use your password";
/// Codes of LocalAuthentication for: too often wrong, no sensor, no finger, locked.
const NO_MORE_TOUCH: [isize; 4] = [-1, -6, -7, -8];

impl Approver for LocalApproval {
    fn ask(&self, title: &str, message: &str, yes: &str, no: &str) -> bool {
        let Some(window) = Window::open(Content {
            title: title.into(),
            text: message.into(),
            buttons: vec![no.into(), yes.into()],
            primary: true,
            corner: true,
            ..Content::default()
        }) else {
            return false;
        };
        let deadline = Instant::now() + QUESTION_TIMEOUT;
        while Instant::now() < deadline {
            match window.next(Duration::from_secs(1)) {
                Some(Event::Button(at)) => return at == 1,
                Some(Event::Closed) => return false,
                _ => (),
            }
        }
        false
    }

    fn note(&self, note: Option<Note>) -> bool {
        let mut shown = self.note.lock().unwrap();
        if shown.as_ref().map(|(shown, ..)| shown) != note.as_ref() {
            *shown = note.map(|note| {
                let window = Window::open(Content {
                    title: note.title.clone(),
                    text: note.text.clone(),
                    buttons: note.button.iter().map(|title| (*title).into()).collect(),
                    primary: true,
                    corner: true,
                    ..Content::default()
                });
                (note, window, Instant::now())
            });
        }
        let Some((note, window, since)) = &mut *shown else {
            return false;
        };
        let mut clicked = false;
        while let Some(event) = window.as_ref().and_then(|it| it.next(Duration::ZERO)) {
            clicked |= matches!(event, Event::Button(_));
            if clicked || event == Event::Closed {
                *window = None;
            }
        }
        if note.button.is_none() && since.elapsed() > NOTE_TIME {
            *window = None;
        }
        clicked
    }

    fn approve(&self, question: &Question) -> ApprovalResult {
        let _prompt = self.prompt.lock().unwrap();
        if question.reason.chars().count() > LONGEST {
            return ApprovalResult::Denied;
        }
        let deadline = Instant::now() + TIMEOUT;
        let touch = window::can_touch();
        let allow = if touch { "Use Password…" } else { "Allow…" };
        let content = Content {
            buttons: vec!["Deny".into(), allow.into()],
            primary: !touch,
            touch,
            ..question.content.clone()
        };
        let granted = match Window::open(content) {
            Some(window) => decide(&window, touch, &question.short, deadline),
            // Only the daemon has windows of its own.
            None => password(&question.short, deadline),
        };
        if granted {
            ApprovalResult::Granted
        } else {
            ApprovalResult::Denied
        }
    }
}

/// Waits for the finger, the password or a no.
fn decide(window: &Window, mut touch: bool, short: &str, deadline: Instant) -> bool {
    const RETRIES: u8 = 5;
    let mut focus = Focus::default();
    let mut focused = true;
    let mut opened = Instant::now();
    let mut failed = 0;
    if touch {
        window.listen();
    }
    while Instant::now() < deadline {
        match window.next(Duration::from_millis(100)) {
            Some(Event::Touch) => return true,
            Some(Event::Closed | Event::Button(0)) => return false,
            Some(Event::Button(_)) => {
                window.deaf("");
                if password(short, deadline) {
                    return true;
                }
                // Changed their mind about the password, not about the question.
                if touch {
                    window.front();
                    window.listen();
                }
            }
            Some(Event::Focus(now)) => {
                // The sensor belongs to whoever has the keyboard.
                if now && !focused && touch {
                    window.listen();
                }
                focused = now;
            }
            Some(Event::NoTouch(code, attempt)) if touch && window.is_current(attempt) => {
                failed += 1;
                if NO_MORE_TOUCH.contains(&code) || failed > RETRIES {
                    touch = false;
                    window.deaf(USE_PASSWORD);
                } else {
                    thread::sleep(Duration::from_millis(300));
                    window.listen();
                }
            }
            Some(Event::NoTouch(..)) => (),
            None => {
                let quiet = unsafe { CGEventSourceSecondsSinceLastEventType(1, u32::MAX) };
                if touch && focus.lost(focused, opened.elapsed(), quiet) {
                    opened = Instant::now();
                    window.front();
                }
            }
        }
    }
    false
}

/// The window of macOS for the password, which also takes a finger.
fn password(short: &str, deadline: Instant) -> bool {
    let mut focus = Focus::default();
    loop {
        match prompt(short, deadline, &mut focus) {
            Some(answer) => return answer,
            // Closing the old window hands the focus back to the app behind
            // it. A new window that opens before that would lose it again.
            None => thread::sleep(Duration::from_millis(300)),
        }
    }
}

/// The Touch ID window only listens to the sensor while it has the focus. An app
/// that comes forward at the same moment, for example because of a click, takes
/// the focus away, and the window stays on screen without reacting to a finger.
/// Then it has to be opened again.
#[derive(Default)]
struct Focus {
    had: bool,
    renewed: u8,
}

impl Focus {
    /// After that the user means to do something else. A click on the window
    /// makes it listen again.
    const RENEWALS: u8 = 3;
    /// Never in the middle of typing or clicking.
    const QUIET: f64 = 0.6;
    const APPEARS: Duration = Duration::from_millis(1500);

    /// Whether the window should be opened again.
    fn lost(&mut self, focused: bool, open_for: Duration, quiet_for: f64) -> bool {
        self.had |= focused;
        let lost = !focused
            && (self.had || open_for > Self::APPEARS)
            && self.renewed < Self::RENEWALS
            && quiet_for > Self::QUIET;
        if lost {
            self.had = false;
            self.renewed += 1;
        }
        lost
    }
}

/// One Touch ID window. No answer means that it has to be opened again.
fn prompt(reason: &str, deadline: Instant, focus: &mut Focus) -> Option<bool> {
    autoreleasepool(|_| unsafe {
        let context = LAContext::new();
        let reason = NSString::from_str(reason);
        let cancel = NSString::from_str("Deny");
        context.setLocalizedCancelTitle(Some(&cancel));
        let (send, receive) = mpsc::sync_channel(1);
        let reply = RcBlock::new(move |success: Bool, _: *mut NSError| {
            let _ = send.try_send(success.as_bool());
        });
        context.evaluatePolicy_localizedReason_reply(
            LAPolicy::DeviceOwnerAuthentication,
            &reason,
            &reply,
        );
        let opened = Instant::now();
        let answer = loop {
            match receive.recv_timeout(Duration::from_millis(100)) {
                Ok(allowed) => break Some(allowed),
                Err(mpsc::RecvTimeoutError::Disconnected) => break Some(false),
                Err(mpsc::RecvTimeoutError::Timeout) if Instant::now() >= deadline => {
                    break Some(false);
                }
                Err(mpsc::RecvTimeoutError::Timeout) => {
                    let quiet = CGEventSourceSecondsSinceLastEventType(1, u32::MAX);
                    if front_program()
                        .is_some_and(|name| focus.lost(name == PROMPT, opened.elapsed(), quiet))
                    {
                        break None;
                    }
                }
            }
        };
        context.invalidate();
        answer
    })
}

/// The program of macOS that shows the Touch ID window.
const PROMPT: &str = "coreautha";

/// The program that has the focus.
pub fn front_process() -> Option<libc::pid_t> {
    let mut serial = [0_u32; 2];
    let mut pid = 0;
    let found =
        unsafe { GetFrontProcess(&mut serial) == 0 && GetProcessPID(&serial, &mut pid) == 0 };
    found.then_some(pid)
}

fn front_program() -> Option<String> {
    let pid = front_process()?;
    let mut name = [0_u8; 64];
    let length = unsafe { libc::proc_name(pid, name.as_mut_ptr().cast(), name.len() as u32) };
    let name = name.get(..usize::try_from(length).ok()?)?;
    Some(String::from_utf8_lossy(name).into_owned()).filter(|name| !name.is_empty())
}

pub fn make_approver(_paths: &crate::paths::Paths) -> anyhow::Result<Box<dyn Approver>> {
    #[cfg(feature = "testing")]
    if let Some(value) = std::env::var_os("KEYFERRY_TEST_APPROVAL") {
        let allow = match value.to_str() {
            Some("allow" | "slow") => true,
            Some("deny") => false,
            _ => anyhow::bail!("Invalid test approval"),
        };
        return Ok(Box::new(TestApproval {
            allow,
            slow: value == "slow",
            log: Mutex::new(_paths.base.join("test-approvals.log")),
        }));
    }
    Ok(Box::new(LocalApproval {
        prompt: Mutex::new(()),
        note: Mutex::new(None),
    }))
}

#[cfg(feature = "testing")]
struct TestApproval {
    allow: bool,
    slow: bool,
    log: Mutex<std::path::PathBuf>,
}

#[cfg(feature = "testing")]
impl TestApproval {
    fn log(&self, name: &str, line: &str) -> std::io::Result<()> {
        use std::{io::Write, os::unix::fs::OpenOptionsExt};
        let path = self.log.lock().unwrap().with_file_name(name);
        let mut file = std::fs::OpenOptions::new()
            .create(true)
            .append(true)
            .mode(0o600)
            .custom_flags(libc::O_NOFOLLOW)
            .open(path)?;
        writeln!(file, "{line}")
    }

    fn answer(&self, reason: &str) -> ApprovalResult {
        let logged = self.log("test-approvals.log", reason);
        if self.slow {
            std::thread::sleep(Duration::from_millis(1500));
        }
        if self.allow && logged.is_ok() && reason.chars().count() <= LONGEST {
            ApprovalResult::Granted
        } else {
            ApprovalResult::Denied
        }
    }
}

#[cfg(feature = "testing")]
impl Approver for TestApproval {
    fn ask(&self, title: &str, message: &str, _yes: &str, _no: &str) -> bool {
        self.answer(&format!("{title} {message}")) == ApprovalResult::Granted
    }

    fn note(&self, note: Option<Note>) -> bool {
        static LAST: Mutex<Option<Note>> = Mutex::new(None);
        let mut last = LAST.lock().unwrap();
        if *last != note {
            let line = note.as_ref().map_or("-".into(), |note| {
                format!(
                    "{} | {} | {}",
                    note.title,
                    note.text,
                    note.button.unwrap_or("-")
                )
            });
            let _ = self.log("test-notes.log", &line);
            *last = note;
        }
        // A test clicks by putting this file there.
        let click = self.log.lock().unwrap().with_file_name("test-note-click");
        std::fs::remove_file(click).is_ok()
    }

    fn approve_run(
        &self,
        question: &Question,
        redactor: &crate::redact::Redactor,
    ) -> ApprovalResult {
        let result = self.answer(&redactor.text(&question.reason));
        if question.reason.chars().count() > LONGEST {
            ApprovalResult::Denied
        } else {
            result
        }
    }

    fn approve(&self, question: &Question) -> ApprovalResult {
        self.answer(&question.reason)
    }
}

/// Shows the windows for a look at them, without a daemon and without any secret.
#[cfg(feature = "testing")]
pub fn preview(kind: &str) -> ! {
    let item = |name: &str, detail: &str, badge: Option<(String, bool)>| Item {
        name: name.into(),
        detail: detail.into(),
        badge,
    };
    let command = match kind {
        "long" => "/bin/sh -c 'curl --silent --header \"Authorization: Bearer $TOKEN\" https://api.example.com/v1/projects | jq .' ".repeat(12),
        _ => "wrangler secret put SHOP_TOKEN --env production".into(),
    };
    let run = Content {
        title: "Let wrangler use these 2 keys?".into(),
        text: "Your agent wants to run a command. It does not see the values.".into(),
        items: vec![
            item("shop-cloudflare", "As CLOUDFLARE_API_TOKEN", Some(("Production".into(), true))),
            item("shop-signing-key", "As a file, its path in SIGNING_KEY", Some(("Test".into(), false))),
        ],
        command: Some(command),
        place: vec!["Program: /opt/homebrew/bin/wrangler".into(), "Folder: /Users/you/Code/shop".into()],
        note: "From now on without asking, but only exactly this command in this folder. You can take that back in the Keyferry app.".into(),
        ..Content::default()
    };
    let kind = kind.to_owned();
    window::beside(move || {
        let local = LocalApproval {
            prompt: Mutex::new(()),
            note: Mutex::new(None),
        };
        let answer = match kind.as_str() {
            "note" => {
                let note = Note {
                    title: "Please sign in to dash.example.com".into(),
                    text: "Your agent needs “shop-key”. Keyferry goes on by itself afterwards.".into(),
                    button: Some("Show Page"),
                };
                let end = Instant::now() + Duration::from_secs(20);
                loop {
                    let clicked = local.note(Some(note.clone()));
                    if clicked || Instant::now() > end {
                        break clicked;
                    }
                    thread::sleep(Duration::from_millis(100));
                }
            }
            "ask" => local.ask(
                "Save the key you just copied?",
                "Your agent asked for it as “shop-key”. You copied 40 characters. Keyferry puts them in the vault and empties the clipboard.",
                "Save",
                "Not This",
            ),
            "many" => {
                let mut question = Question::new("Write these 20 keys into .env?", "Keyferry writes the file itself. Your agent only learns the names.", "test");
                question.content.items = (1..=20)
                    .map(|at| item(&format!("shop-service-key-{at}"), &format!("As SERVICE_API_KEY_{at}"), (at % 4 == 0).then(|| ("Production".into(), true))))
                    .collect();
                question.content.note = "In the file the values are plain text. Claude Code is told not to open it, other programs on this Mac still can.".into();
                question.content.place = vec![];
                local.approve(&question) == ApprovalResult::Granted
            }
            "env" => {
                let question = Question {
                    reason: "test".into(),
                    short: "write 2 secrets into a .env file".into(),
                    content: Content {
                        title: "Write these 2 keys into .env.local?".into(),
                        text: "Keyferry writes the file itself. Your agent only learns the names.".into(),
                        items: vec![
                            item("shop-stripe-test", "As STRIPE_SECRET_KEY", Some(("Test".into(), false))),
                            item("openai", "As OPENAI_API_KEY", None),
                        ],
                        place: vec!["File: /Users/you/Code/shop/.env.local".into()],
                        note: "In the file the values are plain text. Claude Code is told not to open it, other programs on this Mac still can.".into(),
                        ..Content::default()
                    },
                };
                local.approve(&question) == ApprovalResult::Granted
            }
            "copy" => {
                let question = Question::new("Copy this key?", "Keyferry empties the clipboard after 30 seconds.", "copy the secret shop-key to the clipboard")
                    .about(item("shop-key", "", Some(("Production".into(), true))));
                local.approve(&question) == ApprovalResult::Granted
            }
            _ => {
                let question = Question {
                    reason: "test".into(),
                    short: "let wrangler use 2 secrets".into(),
                    content: run,
                };
                local.approve(&question) == ApprovalResult::Granted
            }
        };
        say!("{answer}");
        std::process::exit(0);
    })
}

fn visibly_escaped(character: char) -> bool {
    character.is_control() || INVISIBLE.is_match(character.encode_utf8(&mut [0; 4]))
}

pub fn quote(argument: &str) -> String {
    use std::fmt::Write as _;
    if !argument.is_empty()
        && argument
            .bytes()
            .all(|byte| byte.is_ascii_alphanumeric() || b"-_./:@%+,".contains(&byte))
    {
        return argument.to_owned();
    }
    if argument.chars().any(visibly_escaped) {
        let mut output = String::from("$'");
        for character in argument.chars() {
            match character {
                '\'' => output.push_str("\\'"),
                '\\' => output.push_str("\\\\"),
                character if visibly_escaped(character) => {
                    let code = u32::from(character);
                    if code <= 0xffff {
                        write!(output, "\\u{code:04X}").unwrap();
                    } else {
                        write!(output, "\\U{code:08X}").unwrap();
                    }
                }
                character => output.push(character),
            }
        }
        output.push('\'');
        return output;
    }
    format!("'{}'", argument.replace('\'', "'\\''"))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn prompt_is_opened_again_when_it_lost_the_focus() {
        let soon = Duration::from_millis(200);
        let late = Duration::from_secs(2);
        let mut focus = Focus::default();
        assert!(!focus.lost(false, soon, 9.0), "not on screen yet");
        assert!(!focus.lost(true, soon, 9.0));
        assert!(!focus.lost(false, late, 0.1), "the user is typing");
        assert!(focus.lost(false, late, 0.7));
        assert!(!focus.lost(false, soon, 9.0), "the new one is not up yet");
        assert!(focus.lost(false, late, 9.0));
        assert!(focus.lost(false, late, 9.0));
        assert!(!focus.lost(false, late, 9.0), "enough");
    }

    /// Shows a real Touch ID window for a few seconds:
    /// cargo test --lib real_prompt -- --ignored --nocapture
    #[test]
    #[ignore = "needs a screen"]
    fn real_prompt_gets_the_focus_back() {
        let watch = thread::spawn(|| {
            let mut seen = Vec::new();
            for tick in 0..60 {
                if tick == 8 {
                    let _ = std::process::Command::new("/usr/bin/open")
                        .args(["-a", "Finder"])
                        .status();
                }
                let front = front_program().unwrap_or_default() == PROMPT;
                if seen.last() != Some(&front) {
                    println!("{} ms: focus {front}", tick * 100);
                    seen.push(front);
                }
                thread::sleep(Duration::from_millis(100));
            }
            seen
        });
        let mut focus = Focus::default();
        let deadline = Instant::now() + Duration::from_secs(5);
        while prompt("test itself. This closes by itself", deadline, &mut focus).is_none() {
            println!("opened again");
            thread::sleep(Duration::from_millis(300));
        }
        let seen = watch.join().unwrap();
        assert!(focus.renewed > 0);
        assert!(seen.windows(3).any(|part| part == [true, false, true]));
    }

    #[test]
    fn quotes_arguments_unambiguously() {
        assert_eq!(quote(""), "''");
        assert_eq!(quote("a b"), "'a b'");
        assert_eq!(quote("a'b"), "'a'\\''b'");
        assert_eq!(quote("safe/word"), "safe/word");
        assert_eq!(
            quote("a\n\x1b\u{202e}\u{200b}\u{feff}\u{e0001}\\'"),
            r"$'a\u000A\u001B\u202E\u200B\uFEFF\U000E0001\\\''"
        );
    }
}
