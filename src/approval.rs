use std::{
    ptr,
    sync::{LazyLock, Mutex, mpsc},
    time::Duration,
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
        autoreleasepool(|_| unsafe {
            let context = LAContext::new();
            let reason = NSString::from_str(localized_reason);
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
            let allowed = receive.recv_timeout(TIMEOUT).unwrap_or(false);
            context.invalidate();
            if allowed {
                ApprovalResult::Granted
            } else {
                ApprovalResult::Denied
            }
        })
    }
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
