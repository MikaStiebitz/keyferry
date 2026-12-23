use std::sync::LazyLock;

use anyhow::{Result, ensure};
use regex::Regex;
use serde::Deserialize;
use url::Url;

use crate::vault::Permissions;

static NAME: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r"\A[a-z0-9][a-z0-9-]{0,39}\z").unwrap());
static PERMISSION: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r"\A[a-z][a-z0-9_]{0,63}\z").unwrap());
static OWNER: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r"\A[A-Za-z0-9][A-Za-z0-9-]{0,38}\z").unwrap());
static VALUE: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r"\Agithub_pat_[A-Za-z0-9_]{36,255}\z").unwrap());

fn default_days() -> u16 {
    30
}

#[derive(Debug, Deserialize)]
pub struct TokenRequest {
    pub name: String,
    #[serde(alias = "requested_permissions")]
    pub permissions: Permissions,
    #[serde(default = "default_days")]
    pub expires_in_days: u16,
    #[serde(default)]
    pub description: String,
    pub resource_owner: Option<String>,
    pub project: Option<String>,
}

impl TokenRequest {
    pub fn url(&self) -> Result<Url> {
        ensure!(valid_name(&self.name), "Ungültiger Secret-Name");
        ensure!(
            !self.permissions.is_empty()
                && self.permissions.iter().all(|(key, value)| {
                    PERMISSION.is_match(key)
                        && !matches!(
                            key.as_str(),
                            "name" | "description" | "target_name" | "expires_in"
                        )
                        && matches!(value.as_str(), "read" | "write" | "admin")
                }),
            "Ungültige GitHub-Berechtigungen"
        );
        ensure!(
            (1..=366).contains(&self.expires_in_days),
            "GitHub-Laufzeit muss zwischen 1 und 366 Tagen liegen"
        );
        ensure!(
            valid_note(&self.description),
            "Ungültige GitHub-Beschreibung"
        );
        ensure!(
            self.resource_owner
                .as_ref()
                .is_none_or(|owner| OWNER.is_match(owner)),
            "Ungültiger GitHub-Besitzer"
        );

        let mut url = Url::parse("https://github.com/settings/personal-access-tokens/new")?;
        {
            let mut query = url.query_pairs_mut();
            query
                .append_pair("name", &self.name)
                .append_pair("description", &self.description);
            if let Some(owner) = &self.resource_owner {
                query.append_pair("target_name", owner);
            }
            query.append_pair("expires_in", &self.expires_in_days.to_string());
            query.extend_pairs(&self.permissions);
        }
        Ok(url)
    }
}

/// Notes and descriptions: one visible line, nothing that reorders text.
pub fn valid_note(text: &str) -> bool {
    text.chars().count() <= 200
        && !text.chars().any(|char| {
            char.is_control()
                || matches!(char, '\u{200e}' | '\u{200f}' | '\u{2028}'..='\u{202e}' | '\u{2066}'..='\u{2069}')
        })
}

/// Names of projects follow the user's spelling. Blank means none.
pub fn clean_project(project: Option<String>) -> Result<Option<String>> {
    let project = project
        .map(|text| text.trim().to_owned())
        .filter(|text| !text.is_empty());
    ensure!(
        project
            .as_ref()
            .is_none_or(|text| text.chars().count() <= 40 && valid_note(text)),
        "Ungültiger Projektname"
    );
    Ok(project)
}

pub fn valid_name(name: &str) -> bool {
    NAME.is_match(name)
}

pub fn valid_value(value: &str) -> bool {
    VALUE.is_match(value)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn validates_and_encodes_request() {
        let mut request: TokenRequest = serde_json::from_str(r#"{"name":"docs-1","permissions":{"contents":"read"},"description":"A & B","resource_owner":"Docs-Team"}"#).unwrap();
        let url = request.url().unwrap();
        assert_eq!(
            url.as_str(),
            "https://github.com/settings/personal-access-tokens/new?name=docs-1&description=A+%26+B&target_name=Docs-Team&expires_in=30&contents=read"
        );
        request
            .permissions
            .insert("target_name".into(), "read".into());
        assert!(request.url().is_err());
        request.permissions.remove("target_name");
        request.description.push('\n');
        assert!(request.url().is_err());
        assert!(!valid_name("../docs"));
        assert!(valid_value(&format!("github_pat_{}", "a".repeat(36))));
        assert!(!valid_value(&format!("github_pat_{}\n", "a".repeat(36))));
    }
}
