//! A key from the website of any service. The page can be anything: what the
//! agent learns about it goes through `page`, and never holds a key.

use std::{collections::BTreeMap, fs, path::Path, sync::LazyLock};

use anyhow::{Result, anyhow, ensure};
use base64::{Engine, engine::general_purpose::STANDARD};
use regex::Regex;
use serde::Deserialize;
use url::Url;
use zeroize::Zeroizing;

use crate::{
    date, detect,
    github::{clean_project, valid_name, valid_note},
    secret::SecretValue,
    vault::Environment,
};

pub const APPLE_KEYS: &str = "https://appstoreconnect.apple.com";
const FIELDS: usize = 20;
const PRESSES: usize = 8;
/// Values that a page shows next to the key, such as a client ID.
const ALSO: usize = 5;

static KEY_FILE: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r"\A(?:Auth|Api)Key_([A-Z0-9]{8,16})\.p8\z").unwrap());
static UUID: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(r"\A[0-9a-f]{8}-[0-9a-f]{4}-[0-9a-f]{4}-[0-9a-f]{4}-[0-9a-f]{12}\z").unwrap()
});
/// Services whose keys have no telling shape. The name is part of their domain.
const BY_HOST: &[&str] = &[
    "algolia",
    "apple",
    "clerk",
    "cloudflare",
    "datadog",
    "deepseek",
    "discord",
    "dropbox",
    "expo",
    "firebase",
    "mistral",
    "netlify",
    "paypal",
    "railway",
    "revenuecat",
    "vercel",
];

#[derive(Debug, Deserialize)]
pub struct WebRequest {
    pub name: String,
    pub url: String,
    /// Label of a form field and what goes into it.
    #[serde(default)]
    pub fill: BTreeMap<String, String>,
    /// Labels of buttons on the way to the form. The extension presses only
    /// those that lead to a key.
    #[serde(default)]
    pub press: Vec<String>,
    /// The agent has filled in the form itself, in the user's Chrome. Only the
    /// button that creates the key is left.
    #[serde(default)]
    pub prepared: bool,
    /// Label of the value that is the key, if the page shows several.
    pub take: Option<String>,
    /// Further values of the same page: name for the secret and label on the page.
    #[serde(default)]
    pub also: BTreeMap<String, String>,
    /// Calendar day, for example 2027-03-31.
    pub expires_on: Option<String>,
    #[serde(default)]
    pub description: String,
    pub project: Option<String>,
    pub environment: Option<Environment>,
    #[serde(skip)]
    pub host: String,
    /// Belongs to an Apple key, is no secret and stands on the same page.
    #[serde(skip)]
    pub issuer: Option<String>,
}

impl WebRequest {
    /// Checks everything and returns the address to open.
    pub fn check(&mut self) -> Result<Url> {
        ensure!(valid_name(&self.name), "Invalid secret name");
        ensure!(valid_note(&self.description), "Invalid description");
        ensure!(
            self.fill.len() <= FIELDS
                && self
                    .fill
                    .iter()
                    .flat_map(|(label, value)| [label, value])
                    .all(|text| !text.trim().is_empty() && valid_note(text)),
            "Fill at most {FIELDS} fields, each with a label and a value of one line"
        );
        ensure!(
            self.press.len() <= PRESSES
                && self
                    .press
                    .iter()
                    .all(|label| !label.trim().is_empty() && valid_note(label)),
            "Press at most {PRESSES} buttons, each named by its label"
        );
        ensure!(
            self.take
                .iter()
                .chain(self.also.values())
                .all(|label| !label.trim().is_empty() && valid_note(label)),
            "Name values by their label on the page"
        );
        ensure!(
            self.also.len() <= ALSO
                && self
                    .also
                    .keys()
                    .all(|name| valid_name(name) && *name != self.name),
            "Store at most {ALSO} further values, each under a name of its own"
        );
        date::expiry(self.expires_on.as_deref())?;
        self.project = clean_project(self.project.take())?;
        let invalid = || anyhow!("The address must be a public https:// page");
        let url = Url::parse(&self.url).map_err(|_| invalid())?;
        let host = url.domain().ok_or_else(invalid)?;
        ensure!(
            url.scheme() == "https"
                && url.port().is_none()
                && url.username().is_empty()
                && url.password().is_none()
                && host.contains('.')
                && self.url.len() <= 2000,
            invalid()
        );
        self.host = host.to_owned();
        Ok(url)
    }

    /// Goes on with what is still missing. Says whether there is anything.
    pub fn go_on(&mut self, stored: &[String]) -> bool {
        self.also.retain(|name, _| !stored.contains(name));
        if !stored.contains(&self.name) {
            return true;
        }
        let Some((name, label)) = self.also.pop_first() else {
            return false;
        };
        (self.name, self.take) = (name, Some(label));
        true
    }

    /// Whether a page belongs to the website that the agent named.
    pub fn is_own(&self, origin: &str) -> bool {
        let bare = |host: &str| host.strip_prefix("www.").unwrap_or(host).to_owned();
        Url::parse(origin)
            .ok()
            .and_then(|url| url.host_str().map(bare))
            .is_some_and(|host| host == bare(&self.host))
    }

    /// The service, from the shape of the value or else from the website.
    pub fn provider(&self, found: &'static str) -> &'static str {
        let by_host = || {
            let mut labels = self.host.rsplit('.').skip(1);
            let label = labels.next()?;
            BY_HOST.iter().find(|known| **known == label).copied()
        };
        match found {
            "other" | "jwt" | "private-key" => by_host().unwrap_or(found),
            found => found,
        }
    }

    /// Description, plus what a command needs besides an Apple key.
    pub fn note(&self, file: Option<&str>) -> Option<String> {
        let key = file
            .and_then(|file| KEY_FILE.captures(file))
            .map(|found| format!("Key ID: {}", &found[1]));
        let issuer = key
            .as_ref()
            .and(self.issuer.as_ref())
            .map(|id| format!("Issuer ID: {id}"));
        let certificate = file
            .filter(|file| is_certificate(file))
            .map(|file| format!("File: {file}, in Base64 unless it begins with -----BEGIN"));
        let parts: Vec<_> = Some(self.description.clone())
            .filter(|text| !text.is_empty())
            .into_iter()
            .chain(key)
            .chain(issuer)
            .chain(certificate)
            .collect();
        (!parts.is_empty()).then(|| parts.join(" · "))
    }
}

pub fn valid_issuer(text: &str) -> bool {
    UUID.is_match(text)
}

/// Whether a downloaded file is a key. Anything else belongs to the user.
pub fn is_key_file(text: &str) -> bool {
    text.contains("PRIVATE KEY-----") || detect::identify(text).is_some()
}

/// Whether copied text may be the new key. In doubt it is not: the user would be
/// asked about everything they copy while a request is open.
pub fn looks_like_key(text: &str) -> bool {
    let text = text.trim();
    is_key_file(text)
        || (16..=8192).contains(&text.len())
            && text.bytes().all(|byte| byte.is_ascii_graphic())
            && !text.contains("://")
            && !text.contains('@')
            && text.bytes().any(|byte| byte.is_ascii_alphabetic())
            && text.bytes().any(|byte| byte.is_ascii_digit())
}

/// The largest value the vault takes.
pub const VALUE_MAX: usize = 64 * 1024;

/// The content of a small text file, if it is a key.
pub fn key_file(path: &Path) -> Option<SecretValue> {
    let found = path.symlink_metadata().ok()?;
    if !found.is_file() || found.len() > VALUE_MAX as u64 {
        return None;
    }
    let bytes = Zeroizing::new(fs::read(path).ok()?);
    let certificate = is_certificate(&path.to_string_lossy());
    let value = match std::str::from_utf8(&bytes) {
        Ok(text) if is_key_file(text) || certificate && text.contains("-----BEGIN ") => {
            text.to_owned()
        }
        _ if certificate && !bytes.is_empty() => STANDARD.encode(&bytes),
        _ => return None,
    };
    (value.len() <= VALUE_MAX).then(|| SecretValue::new(Zeroizing::new(value)))
}

/// Certificates, profiles and key stores, by the name of the file. Most are no text.
fn is_certificate(name: &str) -> bool {
    const KINDS: [&str; 9] = [
        "p12",
        "pfx",
        "cer",
        "crt",
        "der",
        "jks",
        "keystore",
        "mobileprovision",
        "provisionprofile",
    ];
    name.rsplit_once('.')
        .is_some_and(|(_, kind)| KINDS.contains(&kind.to_ascii_lowercase().as_str()))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn goes_on_until_every_value_is_there() {
        let mut web = request("https://example.com/keys");
        web.also = [("id-1", "Key ID"), ("url-1", "Endpoint")]
            .map(|(name, label)| (name.into(), label.into()))
            .into();
        assert!(web.go_on(&["id-1".into()]));
        assert_eq!((web.name.as_str(), web.also.len()), ("key-1", 1));
        assert!(web.go_on(&["key-1".into()]));
        assert_eq!(
            (web.name.as_str(), web.take.as_deref()),
            ("url-1", Some("Endpoint"))
        );
        assert!(!web.go_on(&["url-1".into()]));
    }

    fn request(url: &str) -> WebRequest {
        serde_json::from_value(serde_json::json!({"name": "key-1", "url": url})).unwrap()
    }

    #[test]
    fn takes_certificates_but_no_other_downloads() {
        let folder = std::env::temp_dir().join(format!("keyferry-files-{}", std::process::id()));
        fs::create_dir_all(&folder).unwrap();
        let take = |name: &str, content: &[u8]| {
            let path = folder.join(name);
            fs::write(&path, content).unwrap();
            key_file(&path).map(|value| value.expose().to_owned())
        };
        assert_eq!(take("push.CER", b"\x30\x82\xff").as_deref(), Some("MIL/"));
        let pem = "-----BEGIN CERTIFICATE-----\nabc";
        assert_eq!(take("push.crt", pem.as_bytes()).as_deref(), Some(pem));
        assert_eq!(take("photo.png", b"\x30\x82\xff"), None);
        assert_eq!(take("notes.txt", b"hello"), None);
        assert_eq!(take("large.p12", &[255; VALUE_MAX]), None);
        fs::remove_dir_all(folder).unwrap();
        let note = request("https://example.com/").note(Some("push.cer"));
        assert!(note.unwrap().starts_with("File: push.cer"));
    }

    #[test]
    fn only_public_https_pages() {
        for url in [
            "http://dash.cloudflare.com/",
            "https://localhost/",
            "https://127.0.0.1/",
            "https://[::1]/",
            "https://a:b@example.com/",
            "https://example.com:8443/",
            "file:///etc/passwd",
            "javascript:alert(1)",
        ] {
            assert!(request(url).check().is_err(), "{url}");
        }
        let mut good = request("https://dash.cloudflare.com/profile/api-tokens");
        good.check().unwrap();
        assert_eq!(good.host, "dash.cloudflare.com");
        assert_eq!(good.provider("other"), "cloudflare");
        assert_eq!(good.provider("stripe-live"), "stripe-live");
        good.fill.insert("Name".into(), "two\nlines".into());
        assert!(good.check().is_err());
    }

    #[test]
    fn apple_key_keeps_its_ids() {
        let mut request = request("https://appstoreconnect.apple.com/access/integrations/api");
        request.check().unwrap();
        request.description = "Notarize".into();
        assert_eq!(request.note(None).unwrap(), "Notarize");
        request.issuer = Some("00000000-1111-2222-3333-444444444444".into());
        assert_eq!(
            request.note(Some("AuthKey_ABC123DEF4.p8")).unwrap(),
            "Notarize · Key ID: ABC123DEF4 · Issuer ID: 00000000-1111-2222-3333-444444444444"
        );
        assert_eq!(request.provider("private-key"), "apple");
        assert!(valid_issuer(request.issuer.as_deref().unwrap()));
        assert!(!valid_issuer("not an id"));
        assert!(!is_key_file("recovery codes: 1234 5678"));
    }

    #[test]
    fn copied_text_is_a_key_or_not() {
        for text in [
            "aB3dE5gH7jK9mN2pQ4rS6tU8",
            " 0f8fad5b-d9cb-469f-a165-70867728950e\n",
            "-----BEGIN PRIVATE KEY-----\nabc\n-----END PRIVATE KEY-----",
        ] {
            assert!(looks_like_key(text), "{text}");
        }
        for text in [
            "shop-deploy",
            "Read and write access to 2 projects",
            "https://example.com/settings/keys/12345",
            "someone.with.a.long.name1@example.com",
            "aB3dE5gH",
        ] {
            assert!(!looks_like_key(text), "{text}");
        }
    }
}
