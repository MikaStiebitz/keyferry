//! Takes a key out of the output of the command that created it, so that nobody
//! has to see it on the way into the vault.

use std::collections::BTreeMap;

use anyhow::{Result, ensure};
use serde::Deserialize;
use serde_json::Value;
use zeroize::Zeroizing;

use crate::{
    date, detect,
    github::{clean_project, valid_name, valid_note},
    secret::SecretValue,
    vault::Environment,
};

const SECRETS: usize = 5;
const FIELDS: usize = 40;
const FIELD: usize = 80;
/// Shorter ones turn up in harmless text, and more would take too long to look for.
const VALUE_MIN: usize = 6;
const VALUES: usize = 200;
const LENGTH: usize = 32 * 1024;

#[derive(Debug, Deserialize)]
pub struct StoreOutput {
    /// Name for the secret and where its value is in the output: "" is all of it,
    /// "credentials.0.secret" a path in JSON, "API_KEY" a line `API_KEY=value`.
    pub secrets: BTreeMap<String, String>,
    pub project: Option<String>,
    pub environment: Option<Environment>,
    #[serde(default)]
    pub description: String,
    /// Calendar day, for example 2027-03-31.
    pub expires_on: Option<String>,
}

pub enum Found {
    All(Vec<(String, SecretValue)>),
    /// What there is instead. Names only.
    Not(Vec<String>),
}

impl StoreOutput {
    pub fn check(&mut self) -> Result<()> {
        ensure!(
            (1..=SECRETS).contains(&self.secrets.len())
                && self.secrets.keys().all(|name| valid_name(name))
                && self
                    .secrets
                    .values()
                    .all(|path| valid_note(path) && path.len() <= 200),
            "store_output takes 1 to {SECRETS} names, each with the place of its value in the output"
        );
        ensure!(valid_note(&self.description), "Invalid description");
        date::expiry(self.expires_on.as_deref())?;
        self.project = clean_project(self.project.take())?;
        Ok(())
    }

    pub fn find(&self, output: &str) -> Found {
        let json = serde_json::from_str::<Value>(output).ok();
        let values = self
            .secrets
            .iter()
            .map(|(name, path)| {
                let value = match (path.as_str(), &json) {
                    ("", _) => Some(Zeroizing::new(output.trim().to_owned())),
                    (path, Some(json)) => value(json, path),
                    (path, None) => line(output, path),
                }?;
                (!value.is_empty()).then(|| (name.clone(), SecretValue::new(value)))
            })
            .collect::<Option<Vec<_>>>();
        match (values, json) {
            (Some(values), _) => Found::All(values),
            (None, Some(json)) => {
                let mut fields = Vec::new();
                list(&json, String::new(), &mut fields);
                Found::Not(fields)
            }
            (None, None) => Found::Not(
                assignments(output)
                    .filter(|(name, _)| !name.split(' ').any(detect::may_be_key))
                    .map(|(name, _)| name.to_owned())
                    .take(FIELDS)
                    .collect(),
            ),
        }
    }
}

/// Everything in an output that may be a key, to look for it in other texts. Nothing if
/// it is too much for that.
pub fn values(output: &str) -> Option<Vec<Zeroizing<String>>> {
    let mut found = Vec::new();
    if let Ok(json) = serde_json::from_str::<Value>(output) {
        leaves(&json, &mut found);
    }
    let words = output
        .split_whitespace()
        .filter(|word| word.bytes().any(|c| c.is_ascii_digit()));
    found.extend(
        output
            .lines()
            .chain(assignments(output).map(|(_, value)| value))
            .chain(words)
            .map(|text| Zeroizing::new(text.trim().to_owned())),
    );
    found.retain(|value| value.len() >= VALUE_MIN);
    found.sort_unstable_by(|one, two| one.as_str().cmp(two.as_str()));
    found.dedup();
    let length: usize = found.iter().map(|value| value.len()).sum();
    (found.len() <= VALUES && length <= LENGTH).then_some(found)
}

fn leaves(json: &Value, found: &mut Vec<Zeroizing<String>>) {
    match json {
        Value::String(text) => found.push(Zeroizing::new(text.trim().to_owned())),
        Value::Array(entries) => entries.iter().for_each(|entry| leaves(entry, found)),
        Value::Object(entries) => entries.values().for_each(|entry| leaves(entry, found)),
        _ => (),
    }
}

fn at<'a>(json: &'a Value, path: &str) -> Option<&'a Value> {
    if path.is_empty() {
        return Some(json);
    }
    match json {
        Value::Array(entries) => {
            let (index, rest) = path.split_once('.').unwrap_or((path, ""));
            at(entries.get(index.parse::<usize>().ok()?)?, rest)
        }
        // A name may have dots of its own, as in "tls.key".
        Value::Object(entries) => entries.iter().find_map(|(key, value)| {
            let rest = path.strip_prefix(key.as_str())?;
            match rest.strip_prefix('.') {
                Some(rest) => at(value, rest),
                None => rest.is_empty().then_some(value),
            }
        }),
        _ => None,
    }
}

fn value(json: &Value, path: &str) -> Option<Zeroizing<String>> {
    let plain = path.trim_start_matches('$').trim_matches('.');
    match at(json, path).or_else(|| at(json, plain))? {
        Value::Null | Value::Bool(_) => None,
        Value::String(text) => Some(Zeroizing::new(text.trim().to_owned())),
        value => Some(Zeroizing::new(value.to_string())),
    }
}

fn assignments(output: &str) -> impl Iterator<Item = (&str, &str)> {
    output.lines().filter_map(|line| {
        let line = line.trim();
        let (name, value) = line
            .strip_prefix("export ")
            .unwrap_or(line)
            .split_once(['=', ':'])?;
        // A key in Base64 often ends with "=". That is no name.
        if value.trim_matches(['=', ' ', '"', '\'']).is_empty() {
            return None;
        }
        let name = name.trim();
        let plain = |c: char| c.is_ascii_alphanumeric() || matches!(c, '_' | '-' | ' ');
        (!name.is_empty() && name.len() <= FIELD && name.chars().all(plain))
            .then(|| (name, value.trim().trim_matches(['"', '\''])))
    })
}

fn line(output: &str, wanted: &str) -> Option<Zeroizing<String>> {
    let mut hits = assignments(output).filter(|(name, _)| name.eq_ignore_ascii_case(wanted));
    let (_, value) = hits.next()?;
    hits.next()
        .is_none()
        .then(|| Zeroizing::new(value.to_owned()))
}

fn list(value: &Value, path: String, fields: &mut Vec<String>) {
    let below = |key: &str| match path.is_empty() {
        true => key.to_owned(),
        false => format!("{path}.{key}"),
    };
    match value {
        _ if fields.len() >= FIELDS => (),
        Value::Object(entries) => {
            for (key, value) in entries {
                list(value, below(key), fields);
            }
        }
        // Further entries of a list look the same.
        Value::Array(entries) => {
            if let Some(first) = entries.first() {
                list(first, below("0"), fields);
            }
        }
        _ if !path.is_empty()
            && path.len() <= FIELD
            && !path.split('.').any(detect::may_be_key) =>
        {
            fields.push(path)
        }
        _ => (),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn found(path: &str, output: &str) -> Result<String, Vec<String>> {
        let store: StoreOutput =
            serde_json::from_value(serde_json::json!({"secrets": {"new": path}})).unwrap();
        match store.find(output) {
            Found::All(values) => Ok(values[0].1.expose().to_owned()),
            Found::Not(fields) => Err(fields),
        }
    }

    #[test]
    fn takes_the_value_from_any_kind_of_output() {
        assert_eq!(found("", " the-key \n").unwrap(), "the-key");
        let json = r#"{"id": 7, "keys": [{"name": "a", "secret": "the-key"}], "sa": {"k": "v"}}"#;
        assert_eq!(found("keys.0.secret", json).unwrap(), "the-key");
        assert_eq!(found("$.keys.0.secret", json).unwrap(), "the-key");
        assert_eq!(found("sa", json).unwrap(), r#"{"k":"v"}"#);
        let lines = "Created.\nexport KEY_ID=abc\nSECRET_KEY=\"the=key\"\nToken: other\n";
        assert_eq!(found("SECRET_KEY", lines).unwrap(), "the=key");
        assert_eq!(found("token", lines).unwrap(), "other");
    }

    #[test]
    fn says_only_names_when_it_is_not_there() {
        let json = r#"{"id": 7, "keys": [{"secret": "the-key"}, {"secret": "x"}]}"#;
        assert_eq!(
            found("keys.0.token", json).unwrap_err(),
            ["id", "keys.0.secret"]
        );
        assert_eq!(
            found("KEY", "ID=1\nSECRET=x").unwrap_err(),
            ["ID", "SECRET"]
        );
        // Two lines with the same name: not clear which one.
        assert!(found("K", "K=1\nK=2").is_err());
    }

    #[test]
    fn a_key_is_no_name() {
        let key = "aB3dE5gH7jK9mN2pQ4rS6tU8vW0xY2zA4bC6dE8fG0h";
        for output in [
            format!("{key}="),
            format!("Your key:\n{key}==\n"),
            format!("{key}: created"),
            format!(r#"{{"tokens": {{"{key}": {{"id": "x"}}}}}}"#),
        ] {
            let fields = found("KEY", &output).unwrap_err().join(" ");
            assert!(!fields.contains(&key[..12]), "{fields}");
        }
    }

    #[test]
    fn names_with_dots() {
        let json = r#"{"data": {"tls.key": "the-key", ".dockerconfigjson": "x-y"}}"#;
        assert_eq!(found("data.tls.key", json).unwrap(), "the-key");
        assert_eq!(found(".data.tls.key", json).unwrap(), "the-key");
        assert_eq!(found("data..dockerconfigjson", json).unwrap(), "x-y");
        assert_eq!(found("$.data.tls.key", json).unwrap(), "the-key");
    }

    #[test]
    fn all_values_are_known() {
        let has = |output: &str, value: &str| {
            values(output).unwrap().iter().any(|found| **found == value)
        };
        assert!(has(r#"{"a": [{"b": "secret one"}]}"#, "secret one"));
        assert!(has("Done.\nKEY='the-key'\n", "the-key"));
        assert!(has("Your key is ab12cd34 now", "ab12cd34"));
        let long = (0..VALUES + 1).map(|n| format!("line {n:06}\n"));
        assert!(values(&long.collect::<String>()).is_none());
    }

    #[test]
    fn refuses_bad_names() {
        for secrets in [
            serde_json::json!({}),
            serde_json::json!({"../x": ""}),
            serde_json::json!({"a": "b\nc"}),
        ] {
            let mut store: StoreOutput =
                serde_json::from_value(serde_json::json!({"secrets": secrets})).unwrap();
            assert!(store.check().is_err());
        }
    }
}
