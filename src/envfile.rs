//! Reads `.env` files and creates random values, both in the agent's own process,
//! which gets to hear nothing but names.

use anyhow::{Result, ensure};
use zeroize::Zeroizing;

use crate::{detect, github::valid_name, keychain::random};

/// Letters and digits that nobody mixes up.
const LETTERS: &[u8] = b"ABCDEFGHJKLMNPQRSTUVWXYZabcdefghijkmnpqrstuvwxyz23456789";
/// Variables with these words hold something that stays private.
const PRIVATE: &[&str] = &[
    "key",
    "token",
    "secret",
    "password",
    "passwd",
    "pass",
    "pwd",
    "credential",
    "credentials",
    "auth",
    "dsn",
    "salt",
    "pepper",
    "seed",
    "mnemonic",
    "apikey",
    "webhook",
    "signature",
];
/// These end up in the browser or in an app, where everybody can read them.
const PUBLIC: &[&str] = &[
    "NEXT_PUBLIC_",
    "PUBLIC_",
    "VITE_",
    "EXPO_PUBLIC_",
    "REACT_APP_",
    "NUXT_PUBLIC_",
    "GATSBY_",
];
const VALUE_MIN: usize = 8;
const NAME_MAX: usize = 40;

/// The variables of a file in the order in which they stand there.
pub fn parse(text: &str) -> Vec<(&str, Zeroizing<String>)> {
    let mut found: Vec<(&str, Zeroizing<String>)> = Vec::new();
    let mut rest = text;
    while !rest.is_empty() {
        let (line, after) = rest.split_once('\n').unwrap_or((rest, ""));
        rest = after;
        let line = line.trim();
        let Some((name, value)) = line.strip_prefix("export ").unwrap_or(line).split_once('=')
        else {
            continue;
        };
        let name = name.trim();
        let plain = |c: char| c.is_ascii_alphanumeric() || c == '_';
        if name.is_empty() || !name.chars().all(plain) {
            continue;
        }
        let value = value.trim_start();
        let quote = value
            .chars()
            .next()
            .filter(|c| matches!(c, '"' | '\'' | '`'));
        let value = match quote {
            Some(quote) => {
                // Keys often stand over several lines.
                let start = value.as_ptr() as usize - text.as_ptr() as usize + 1;
                let Some(end) = closing(&text[start..], quote) else {
                    continue;
                };
                rest = text[start + end + 1..]
                    .split_once('\n')
                    .map_or("", |(_, after)| after);
                let inner = &text[start..start + end];
                Zeroizing::new(match quote {
                    '"' => inner.replace("\\n", "\n").replace("\\\"", "\""),
                    _ => inner.to_owned(),
                })
            }
            None => {
                let end = value.find(" #").unwrap_or(value.len());
                Zeroizing::new(value[..end].trim().to_owned())
            }
        };
        // The last one counts, as everywhere.
        found.retain(|(known, _)| *known != name);
        found.push((name, value));
    }
    found
}

fn closing(text: &str, quote: char) -> Option<usize> {
    let mut escaped = false;
    text.char_indices().find_map(|(at, c)| {
        let end = c == quote && !escaped;
        escaped = c == '\\' && !escaped && quote == '"';
        end.then_some(at)
    })
}

/// Whether a variable holds something that belongs into the vault.
pub fn is_secret(variable: &str, value: &str) -> bool {
    let placeholder = value.len() < VALUE_MIN
        || value.contains("${")
        || value.starts_with(['<', '$'])
        || [
            "your",
            "changeme",
            "change-me",
            "xxxx",
            "example",
            "placeholder",
        ]
        .iter()
        .any(|word| value.to_ascii_lowercase().starts_with(word));
    if placeholder {
        return false;
    }
    if detect::identify(value).is_some() {
        return true;
    }
    let words = variable.to_ascii_lowercase();
    !PUBLIC.iter().any(|prefix| variable.starts_with(prefix))
        && !words.contains("publishable")
        && !words.contains("public_key")
        && words.split('_').any(|word| PRIVATE.contains(&word))
}

/// STRIPE_SECRET_KEY becomes stripe-secret-key, or shop-stripe-secret-key.
pub fn secret_name(prefix: Option<&str>, variable: &str) -> Result<String> {
    let mut name = variable
        .to_ascii_lowercase()
        .split('_')
        .filter(|word| !word.is_empty())
        .collect::<Vec<_>>()
        .join("-");
    if let Some(prefix) = prefix {
        name = format!("{prefix}-{name}");
    }
    name.truncate(NAME_MAX);
    let name = name.trim_end_matches('-').to_owned();
    ensure!(valid_name(&name), "Invalid secret name “{name}”");
    Ok(name)
}

/// A new random value. `length` counts bytes, or characters for a password.
pub fn generate(kind: &str, length: Option<usize>) -> Result<Zeroizing<String>> {
    use base64::{Engine, engine::general_purpose};
    let length = length.unwrap_or(32);
    ensure!(
        (16..=128).contains(&length),
        "The length must be between 16 and 128"
    );
    let bytes = random::<128>()?;
    let bytes = &bytes[..length];
    Ok(Zeroizing::new(match kind {
        "hex" => hex::encode(bytes),
        "base64" => general_purpose::STANDARD.encode(bytes),
        "base64url" => general_purpose::URL_SAFE_NO_PAD.encode(bytes),
        "password" => {
            let mut password = String::with_capacity(length);
            while password.len() < length {
                let even = 256 - 256 % LETTERS.len();
                for byte in random::<128>()?.iter().map(|&byte| byte as usize) {
                    if byte < even && password.len() < length {
                        password.push(LETTERS[byte % LETTERS.len()].into());
                    }
                }
            }
            password
        }
        _ => anyhow::bail!("The kind must be hex, base64, base64url or password"),
    }))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reads_what_people_write_into_env_files() {
        let text = "# comment\nPORT=3000\nexport API_KEY = abc # why\nQUOTED=\"a # b\\nc\"\n\
            PEM='-----BEGIN\nmiddle\nEND-----'\nAFTER=1\nno assignment\nBAD NAME=1\nPORT=4000\nOPEN=\"never";
        let found = parse(text);
        let found: Vec<_> = found
            .iter()
            .map(|(name, value)| (*name, value.as_str()))
            .collect();
        assert_eq!(
            found,
            [
                ("API_KEY", "abc"),
                ("QUOTED", "a # b\nc"),
                ("PEM", "-----BEGIN\nmiddle\nEND-----"),
                ("AFTER", "1"),
                ("PORT", "4000"),
            ]
        );
    }

    #[test]
    fn knows_what_is_private() {
        let database = concat!("postgres://app:", "hunter2hunter2", "@db.example.com/app");
        for (variable, value) in [
            ("JWT_SECRET", "a-long-private-value"),
            ("DB_PASSWORD", "correct-horse"),
            ("DATABASE_URL", database),
        ] {
            assert!(is_secret(variable, value), "{variable}");
        }
        for (variable, value) in [
            ("NODE_ENV", "production"),
            ("NEXT_PUBLIC_ANALYTICS_KEY", "abcdefghijkl"),
            ("STRIPE_PUBLISHABLE_KEY", "abcdefghijkl"),
            ("API_KEY", "your-key-here"),
            ("API_KEY", "${OTHER_KEY}"),
            ("API_KEY", "short"),
            ("MONKEY_NAME", "abcdefghijkl"),
        ] {
            assert!(!is_secret(variable, value), "{variable}");
        }
    }

    #[test]
    fn names_follow_the_variable() {
        assert_eq!(secret_name(None, "STRIPE_KEY").unwrap(), "stripe-key");
        assert_eq!(
            secret_name(Some("shop"), "_DB__URL").unwrap(),
            "shop-db-url"
        );
        assert_eq!(secret_name(None, &"LONG_".repeat(20)).unwrap().len(), 39);
        assert!(secret_name(Some("../x"), "A").is_err());
    }

    #[test]
    fn random_values_have_the_length_and_differ() {
        for (kind, length) in [
            ("hex", 64),
            ("base64", 44),
            ("base64url", 43),
            ("password", 32),
        ] {
            let one = generate(kind, None).unwrap();
            assert_eq!(one.len(), length, "{kind}");
            assert_ne!(one, generate(kind, None).unwrap());
        }
        assert!(generate("hex", Some(8)).is_err());
        assert!(generate("other", None).is_err());
    }
}
