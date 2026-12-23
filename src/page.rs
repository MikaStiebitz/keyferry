//! What the extension says about the page of an open request, so the agent can
//! correct what it asked for. Everything in here was written by a website: it is
//! data and never an instruction. A key must never get through, so the extension
//! sends no field values, and whatever could be a key is cut out once more here.

use std::sync::LazyLock;

use regex::Regex;
use serde::{Deserialize, Serialize};
use url::Url;

use crate::detect;

const FIELDS: usize = 30;
const OPTIONS: usize = 40;
const BUTTONS: usize = 25;
const MESSAGES: usize = 5;
const LABEL: usize = 80;
const MESSAGE: usize = 200;
/// Longer runs of letters are no words.
const WORD: usize = 28;
const CUT: &str = "[removed]";

static KEY: LazyLock<Regex> = LazyLock::new(|| Regex::new(&detect::PAGE_PATTERN).unwrap());

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum PageState {
    /// The form is filled in, and the user creates the key.
    Ready,
    /// Another website, for example to sign in.
    Elsewhere,
    /// The page asks for a password or a code.
    SignIn,
    /// Some of the named fields are not set.
    FieldsNotSet,
    /// Everything is set, but no button to go on is clear.
    NoButton,
    /// The button was pressed, and the form is still there.
    NotAccepted,
    /// The button was pressed. The key should appear.
    Created,
}

impl PageState {
    /// Whether nothing goes on until the agent changes its request.
    pub fn needs_agent(self) -> bool {
        matches!(
            self,
            Self::FieldsNotSet | Self::NoButton | Self::NotAccepted
        )
    }

    pub fn next_step(self) -> &'static str {
        match self {
            Self::Ready => {
                "The form is filled in. The user checks it and creates the key. Keep waiting."
            }
            Self::Elsewhere | Self::SignIn => {
                "The page wants the user to sign in or enter a code. Tell them, and keep waiting."
            }
            Self::FieldsNotSet => {
                "Some fields could not be set. Send the same request again, with the same name and url, and correct `fill` with the names and options in `page`. If a field is behind another button, name that button in `press`. The open page takes over the change. If it needs more access than the task does, ask the user."
            }
            Self::NoButton => {
                "The form is filled in, but the button to go on is not clear. Send the same request again, with the same name and url, and name the button from `page` in `press`."
            }
            Self::NotAccepted => {
                "The website did not accept the form. Correct `fill` with what `page` says and send the same request again, with the same name and url."
            }
            Self::Created => {
                "The key was requested on the page, and Keyferry waits for it to appear. Keep waiting. If it stays like this, ask the user to copy the key there and click \"Save copied key\"."
            }
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Field {
    pub name: String,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub options: Vec<String>,
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub required: bool,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct PageReport {
    pub state: PageState,
    pub address: String,
    /// From `fill`, with the options that the page offers for them.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub not_set: Vec<Field>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub other_fields: Vec<Field>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub buttons: Vec<String>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub messages: Vec<String>,
}

impl PageReport {
    /// `own` says whether the page belongs to the website of the request. About
    /// others the agent learns only where the user is.
    pub fn clean(&mut self, origin: &str, own: bool) {
        self.address = match Url::parse(&self.address) {
            Ok(url) if own && url.origin().ascii_serialization() == origin => {
                let path = url.path().split('/').map(|part| text(part, LABEL));
                format!("{origin}{}", path.collect::<Vec<_>>().join("/"))
            }
            _ => origin.to_owned(),
        };
        if !own {
            self.state = PageState::Elsewhere;
            self.not_set.clear();
            self.other_fields.clear();
            self.buttons.clear();
            self.messages.clear();
        }
        for fields in [&mut self.not_set, &mut self.other_fields] {
            fields.truncate(FIELDS);
            for field in fields {
                field.name = text(&field.name, LABEL);
                texts(&mut field.options, OPTIONS, LABEL);
            }
        }
        texts(&mut self.buttons, BUTTONS, LABEL);
        texts(&mut self.messages, MESSAGES, MESSAGE);
    }
}

fn texts(list: &mut Vec<String>, count: usize, length: usize) {
    list.truncate(count);
    for entry in list {
        *entry = text(entry, length);
    }
}

/// One line without anything that could be a key.
fn text(raw: &str, length: usize) -> String {
    let words: Vec<_> = raw
        .split(|c: char| c.is_whitespace() || c.is_control())
        .filter(|word| !word.is_empty())
        .map(|word| if secret(word) { CUT } else { word })
        .collect();
    words.join(" ").chars().take(length).collect()
}

fn secret(word: &str) -> bool {
    let run = |least: usize, digit: bool| {
        word.split(|c: char| !c.is_alphanumeric()).any(|part| {
            part.chars().count() >= least
                && (!digit
                    || part.chars().any(|c| c.is_ascii_digit())
                        && part.chars().any(char::is_alphabetic))
        })
    };
    KEY.is_match(word) || run(WORD, false) || run(12, true)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn report(text: &str) -> PageReport {
        serde_json::from_value(serde_json::json!({
            "state": "fields_not_set",
            "address": "https://example.com/settings/keys?token=abc#x",
            "not_set": [{"name": "Permissions", "options": ["Read only", text]}],
            "buttons": ["Generate token", text],
            "messages": [text],
        }))
        .unwrap()
    }

    #[test]
    fn labels_stay_and_keys_are_cut_out() {
        let mut page = report("Read and write (publish and stage)");
        page.clean("https://example.com", true);
        assert_eq!(page.address, "https://example.com/settings/keys");
        assert_eq!(page.buttons[1], "Read and write (publish and stage)");
        for key in [
            concat!("npm", "_aB3dE5gH7jK9mN2pQ4rS6tU8vW0xY2zA4bC6"),
            "aB3dE5gH7jK9mN2p",
            "0f8fad5b-d9cb-469f-a165-70867728950e",
            "abcdefghijklmnopqrstuvwxyzabcdef",
        ] {
            let mut page = report(&format!("Your key: {key}\nCopy it"));
            page.clean("https://example.com", true);
            let all = serde_json::to_string(&page).unwrap();
            assert!(!all.contains(key), "{all}");
            assert_eq!(page.messages[0], "Your key: [removed] Copy it");
        }
    }

    #[test]
    fn other_websites_stay_private() {
        let mut page = report("someone@example.com");
        page.clean("https://accounts.example.org", false);
        assert_eq!(page.state, PageState::Elsewhere);
        assert_eq!(page.address, "https://accounts.example.org");
        assert!(page.not_set.is_empty() && page.buttons.is_empty() && page.messages.is_empty());
    }

    #[test]
    fn long_reports_are_cut_short() {
        let mut page = report(&"word ".repeat(500));
        page.buttons = vec!["x".into(); 500];
        page.clean("https://example.com", true);
        assert!(page.messages[0].len() <= MESSAGE && page.buttons.len() == BUTTONS);
    }
}
