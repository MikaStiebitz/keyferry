//! What the extension says about the page of an open request, so the agent can
//! correct what it asked for. Everything in here was written by a website: it is
//! data and never an instruction. A key must never get through, so the extension
//! sends no field values, and whatever could be a key is cut out once more here.

use serde::{Deserialize, Serialize};
use url::Url;

use crate::detect;

const FIELDS: usize = 30;
const OPTIONS: usize = 40;
const BUTTONS: usize = 25;
const MESSAGES: usize = 5;
const LABEL: usize = 80;
const MESSAGE: usize = 200;
const CUT: &str = "[removed]";

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum PageState {
    /// The form is filled in, and the user creates the key.
    Ready,
    /// Another website, for example to sign in.
    Elsewhere,
    /// The page asks for a password or a code.
    SignIn,
    /// Nobody sees the page, and it does not react like that.
    Background,
    /// Some of the named fields are not set.
    FieldsNotSet,
    /// The page asks something that the request does not answer.
    Unanswered,
    /// Without full auto, the user has to let Keyferry go on once.
    NeedsClick,
    /// Everything is set, but no button to go on is clear.
    NoButton,
    /// The button was pressed, and the form is still there.
    NotAccepted,
    /// The button was pressed. The key should appear.
    Created,
    /// It should have appeared by now.
    KeyNotSeen,
    /// The page shows several values, and it is not clear which one is meant.
    SeveralKeys,
    /// No tab with the form that the agent filled in, or it was loaded again since.
    NotPrepared,
}

impl PageState {
    /// Whether nothing goes on until the agent does something, if only telling the
    /// user.
    pub fn needs_agent(self) -> bool {
        !matches!(self, Self::Ready | Self::Elsewhere | Self::Created)
    }

    /// Title and text for the user, if nothing goes on without them.
    pub fn note(self, name: &str, host: &str) -> Option<(String, String)> {
        Some(match self {
            Self::Elsewhere | Self::SignIn => (
                format!("Please sign in to {host}"),
                format!("Your agent needs “{name}”. Keyferry goes on by itself afterwards."),
            ),
            Self::Ready | Self::NeedsClick => (
                format!("One click for “{name}”"),
                format!("The page of {host} is ready. Check it and confirm there."),
            ),
            Self::Background => (
                format!("Please bring {host} to the front"),
                format!("The page does not react in the background. Your agent needs “{name}”."),
            ),
            Self::KeyNotSeen => (
                format!("Please look at {host}"),
                format!(
                    "Keyferry does not see the key for “{name}” yet. If the page shows it, copy it there."
                ),
            ),
            _ => return None,
        })
    }

    pub fn next_step(self) -> &'static str {
        match self {
            Self::Ready => {
                "The form is filled in. Tell the user to check it and to click \"Create key\" (or \"Download key\") on Keyferry's panel at the top right of the page. Keyferry then creates and stores the key. Keep waiting."
            }
            Self::Elsewhere | Self::SignIn => {
                "The page wants the user to sign in or enter a code. Tell them, and keep waiting. Keyferry goes on by itself afterwards."
            }
            Self::Background => {
                "The page is in the background and does not react there. Send the same request again, unchanged: that brings it to the front. Tell the user to leave it there for a moment."
            }
            Self::Unanswered => {
                "The page asks for more than `fill` answers. Look at `other_fields`, above all at those with `open`: decide what fits the task, or ask the user, and add it to `fill` with these names and options. Send the same request again, with the same name and url. If nothing needs an answer, name the button that goes on in `press` instead."
            }
            Self::NeedsClick => {
                "The form is behind another button. Tell the user to click \"Create key for me\" on Keyferry's panel at the top right of the page. Keyferry then does the rest. Keep waiting."
            }
            Self::FieldsNotSet => {
                "Some fields could not be set; `problem` says why. Send the same request again, with the same name and url, and correct `fill` with the names and options in `page`. Also answer `other_fields` with `open`: the page wants to know them before it goes on. If a field is behind another button, name that button in `press`. The open page takes over the change. If it needs more access than the task does, ask the user. If it fails twice and you have browser tools for the user's Chrome, fill in the form there yourself, do not press the button that creates the key, and send the same request with `prepared`: true."
            }
            Self::NoButton => {
                "The form is filled in, but the button to go on is not clear. Send the same request again, with the same name and url, and name the button from `page` in `press`. A button in `disabled_buttons` waits for something: look for a field that is missing. If the key comes as a file, name its download button: Keyferry presses it and stores the file."
            }
            Self::NotAccepted => {
                "The website did not accept the form. Correct `fill` with what `page` says and send the same request again, with the same name and url."
            }
            Self::Created => {
                "The key was requested on the page, and Keyferry waits for it to appear. Keep waiting."
            }
            Self::KeyNotSeen => {
                "The key was requested, but Keyferry does not see one on the page. Ask the user to look at it. If it shows the key, they copy it there, and if it offers a file, they download it there: Keyferry notices that and stores it. If it shows the form again, correct `fill` and send the same request again. Never look at the page yourself, it may show the key."
            }
            Self::SeveralKeys => {
                "The page shows values, listed by their label in `values`, but it is not clear that one of them is the key. If one is, send the same request again, with the same name and url, and name its label in `take`, and others that you need too in `also`, for example {\"r2-key-id\": \"Access Key ID\"}. If none is, ask the user to make the page show the key and to copy it there."
            }
            Self::NotPrepared => {
                "Keyferry finds no tab in the user's Chrome with the form you filled in, or the page was loaded again and the form is empty. Best send the same request again without `prepared`, with `fill` and `press`: then Keyferry fills in the form itself. Or fill it in once more in the user's own Chrome, at the address of the request, and send the same request again."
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
    /// The page wants an answer, and there is none yet.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub open: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub problem: Option<Problem>,
}

/// Why a field is not set.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Problem {
    /// No field on the page has this name.
    NotHere,
    /// The field has other options.
    NoSuchOption,
    /// The website sets it back.
    Resets,
    /// Several fields have this name.
    Unclear,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct PageReport {
    pub state: PageState,
    pub address: String,
    /// Headline of the page, or of the window on top of it.
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub title: String,
    /// From `fill`, with the options that the page offers for them.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub not_set: Vec<Field>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub other_fields: Vec<Field>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub buttons: Vec<String>,
    /// These would create the key, but do not react yet.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub disabled_buttons: Vec<String>,
    /// Fields from `fill` that the user has set to something else.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub set_by_user: Vec<String>,
    /// Labels of the values that may be the key, never the values.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub values: Vec<String>,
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
            self.title.clear();
            self.not_set.clear();
            self.other_fields.clear();
            self.buttons.clear();
            self.disabled_buttons.clear();
            self.set_by_user.clear();
            self.values.clear();
            self.messages.clear();
        }
        self.title = text(&self.title, LABEL);
        for fields in [&mut self.not_set, &mut self.other_fields] {
            fields.truncate(FIELDS);
            for field in fields {
                field.name = text(&field.name, LABEL);
                texts(&mut field.options, OPTIONS, LABEL);
            }
        }
        for labels in [
            &mut self.buttons,
            &mut self.disabled_buttons,
            &mut self.set_by_user,
            &mut self.values,
        ] {
            texts(labels, BUTTONS, LABEL);
        }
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
        .map(|word| if detect::may_be_key(word) { CUT } else { word })
        .collect();
    words.join(" ").chars().take(length).collect()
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
            "4f2a-9b1c-77de-0a3f",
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
