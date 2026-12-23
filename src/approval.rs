use std::{
    ptr,
    sync::{LazyLock, Mutex, mpsc},
    thread,
    time::{Duration, Instant},
};

use block2::RcBlock;
use core_foundation::{base::TCFType, string::CFString};
use core_foundation_sys::{base::CFOptionFlags, string::CFStringRef, url::CFURLRef};
use objc2::{rc::autoreleasepool, runtime::Bool};
use objc2_foundation::{NSError, NSString};
use objc2_local_authentication::{LAContext, LAPolicy};
use regex::Regex;

const TIMEOUT: Duration = Duration::from_secs(120);
const QUESTION_TIMEOUT: Duration = Duration::from_secs(600);
// Levels of CFUserNotification.
const NOTE: CFOptionFlags = 1;
const CAUTION: CFOptionFlags = 2;
static INVISIBLE: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(r"[\p{Default_Ignorable_Code_Point}\p{Bidi_Control}\p{Zl}\p{Zp}]").unwrap()
});

unsafe extern "C" {
    fn CFUserNotificationDisplayAlert(
        timeout: f64,
        flags: CFOptionFlags,
        icon: CFURLRef,
        sound: CFURLRef,
        localization: CFURLRef,
        header: CFStringRef,
        message: CFStringRef,
        default_button: CFStringRef,
        alternate_button: CFStringRef,
        other_button: CFStringRef,
        response: *mut CFOptionFlags,
    ) -> i32;
}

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

pub trait Approver: Send + Sync {
    fn approve(&self, reason: &str) -> ApprovalResult;

    fn approve_run(&self, reason: &str, _redactor: &crate::redact::Redactor) -> ApprovalResult {
        self.approve(reason)
    }

    /// A question without Touch ID. Gives nothing away, only takes something in.
    fn ask(&self, title: &str, message: &str, yes: &str, no: Option<&str>) -> bool;
}

struct LocalApproval(Mutex<()>);

impl Approver for LocalApproval {
    fn ask(&self, title: &str, message: &str, yes: &str, no: Option<&str>) -> bool {
        // The default button answers 0.
        alert(QUESTION_TIMEOUT, NOTE, title, message, yes, no) == Some(0)
    }

    fn approve(&self, reason: &str) -> ApprovalResult {
        let _prompt = self.0.lock().unwrap();
        let count = reason.chars().count();
        if count > 4000 {
            return ApprovalResult::Denied;
        }
        let localized_reason = if count > 300 {
            if !show_details(reason) {
                return ApprovalResult::Denied;
            }
            "confirm the approval with the details you just saw"
        } else {
            reason
        };
        let deadline = Instant::now() + TIMEOUT;
        let mut focus = Focus::default();
        loop {
            match prompt(localized_reason, deadline, &mut focus) {
                Some(true) => return ApprovalResult::Granted,
                Some(false) => return ApprovalResult::Denied,
                // Closing the old window hands the focus back to the app behind
                // it. A new window that opens before that would lose it again.
                None => thread::sleep(Duration::from_millis(300)),
            }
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

/// The name of the program that has the focus.
fn front_program() -> Option<String> {
    let mut serial = [0_u32; 2];
    let mut pid = 0;
    let mut name = [0_u8; 64];
    let length = unsafe {
        if GetFrontProcess(&mut serial) != 0 || GetProcessPID(&serial, &mut pid) != 0 {
            return None;
        }
        libc::proc_name(pid, name.as_mut_ptr().cast(), name.len() as u32)
    };
    let name = name.get(..usize::try_from(length).ok()?)?;
    Some(String::from_utf8_lossy(name).into_owned()).filter(|name| !name.is_empty())
}

fn show_details(reason: &str) -> bool {
    alert(
        TIMEOUT,
        CAUTION,
        "Keyferry approval",
        reason,
        "Deny",
        Some("Continue"),
    ) == Some(1)
}

/// Which button was clicked: 0 for the default one, 1 for the other.
fn alert(
    timeout: Duration,
    level: CFOptionFlags,
    title: &str,
    message: &str,
    default: &str,
    other: Option<&str>,
) -> Option<CFOptionFlags> {
    let title = CFString::new(title);
    let message = CFString::new(message);
    let default = CFString::new(default);
    let other = other.map(CFString::new);
    let mut response = 0;
    let status = unsafe {
        CFUserNotificationDisplayAlert(
            timeout.as_secs_f64(),
            level,
            ptr::null(),
            ptr::null(),
            ptr::null(),
            title.as_concrete_TypeRef(),
            message.as_concrete_TypeRef(),
            default.as_concrete_TypeRef(),
            other
                .as_ref()
                .map_or(ptr::null(), TCFType::as_concrete_TypeRef),
            ptr::null(),
            &mut response,
        )
    };
    (status == 0).then_some(response)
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
    Ok(Box::new(LocalApproval(Mutex::new(()))))
}

#[cfg(feature = "testing")]
struct TestApproval {
    allow: bool,
    slow: bool,
    log: Mutex<std::path::PathBuf>,
}

#[cfg(feature = "testing")]
impl Approver for TestApproval {
    fn ask(&self, title: &str, message: &str, _yes: &str, _no: Option<&str>) -> bool {
        self.approve(&format!("{title} {message}")) == ApprovalResult::Granted
    }

    fn approve_run(&self, reason: &str, redactor: &crate::redact::Redactor) -> ApprovalResult {
        let result = self.approve(&redactor.text(reason));
        if reason.chars().count() > 4000 {
            ApprovalResult::Denied
        } else {
            result
        }
    }

    fn approve(&self, reason: &str) -> ApprovalResult {
        use std::{io::Write, os::unix::fs::OpenOptionsExt};
        let path = self.log.lock().unwrap();
        let logged = std::fs::OpenOptions::new()
            .create(true)
            .append(true)
            .mode(0o600)
            .custom_flags(libc::O_NOFOLLOW)
            .open(&*path)
            .and_then(|mut file| writeln!(file, "{reason}"));
        if self.slow {
            std::thread::sleep(Duration::from_millis(1500));
        }
        if self.allow && logged.is_ok() && reason.chars().count() <= 4000 {
            ApprovalResult::Granted
        } else {
            ApprovalResult::Denied
        }
    }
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
