use std::sync::LazyLock;

use anyhow::{Result, bail, ensure};
use regex::Regex;
use serde::Deserialize;
use url::Url;

use crate::{date, vault::Permissions};

static NAME: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r"\A[a-z0-9][a-z0-9-]{0,39}\z").unwrap());
static PERMISSION: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r"\A[a-z][a-z0-9_]{0,63}\z").unwrap());
static OWNER: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r"\A[A-Za-z0-9][A-Za-z0-9-]{0,38}\z").unwrap());
static VALUE: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r"\Agithub_pat_[A-Za-z0-9_]{36,255}\z").unwrap());

const DEFAULT_DAYS: u16 = 30;

#[derive(Debug, Deserialize)]
pub struct TokenRequest {
    pub name: String,
    #[serde(alias = "requested_permissions")]
    pub permissions: Permissions,
    pub expires_in_days: Option<u16>,
    /// Calendar day, for example 2027-03-31. Takes the place of `expires_in_days`.
    pub expires_on: Option<String>,
    #[serde(default)]
    pub description: String,
    pub resource_owner: Option<String>,
    pub project: Option<String>,
}

impl TokenRequest {
    /// GitHub counts in days, so a date becomes the number of days from today.
    pub fn days(&self) -> Result<u16> {
        let days = match (&self.expires_on, self.expires_in_days) {
            (Some(_), Some(_)) => bail!("Give either expires_on or expires_in_days, not both"),
            (Some(date), None) => u16::try_from(date::days_until(date)?)?,
            (None, days) => days.unwrap_or(DEFAULT_DAYS),
        };
        ensure!(
            (1..=366).contains(&days),
            "A GitHub token must be valid for 1 to 366 days"
        );
        Ok(days)
    }

    pub fn url(&self) -> Result<Url> {
        ensure!(valid_name(&self.name), "Invalid secret name");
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
            "Invalid GitHub permissions"
        );
        ensure!(valid_note(&self.description), "Invalid GitHub description");
        ensure!(
            self.resource_owner
                .as_ref()
                .is_none_or(|owner| OWNER.is_match(owner)),
            "Invalid GitHub owner"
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
            query.append_pair("expires_in", &self.days()?.to_string());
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
/// Keys in this group belong to no project in particular and serve all of them.
pub const SHARED_PROJECT: &str = "Shared";

pub fn clean_project(project: Option<String>) -> Result<Option<String>> {
    let project = project
        .map(|text| text.trim().to_owned())
        .filter(|text| !text.is_empty())
        // One spelling, so that the keys for every project stay together.
        .map(|text| match text.eq_ignore_ascii_case(SHARED_PROJECT) {
            true => SHARED_PROJECT.to_owned(),
            false => text,
        });
    ensure!(
        project
            .as_ref()
            .is_none_or(|text| text.chars().count() <= 40 && valid_note(text)),
        "Invalid project name"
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
        request.description.pop();
        let day = |days| (date::today().unwrap() + time::Duration::days(days)).to_string();
        request.expires_on = Some(day(45));
        assert!(request.url().unwrap().as_str().contains("&expires_in=45&"));
        request.expires_in_days = Some(7);
        assert!(request.url().is_err());
        request.expires_in_days = None;
        for days in [0, 367] {
            request.expires_on = Some(day(days));
            assert!(request.url().is_err());
        }
        assert!(!valid_name("../docs"));
        assert!(valid_value(&format!("github_pat_{}", "a".repeat(36))));
        assert!(!valid_value(&format!("github_pat_{}\n", "a".repeat(36))));
    }
}
