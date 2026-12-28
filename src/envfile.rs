//! Reads `.env` files and creates random values, both in the agent's own process,
//! which gets to hear nothing but names.

use std::ops::Range;

use anyhow::{Result, bail, ensure};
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

const BEGIN: &str = "-----BEGIN ";
const END: &str = "-----END ";

/// The variables of a file in the order in which they stand there. A key over several
/// lines belongs to its variable, also without quotes. Its lines are never names.
pub fn parse(text: &str) -> Vec<(&str, Zeroizing<String>)> {
    let mut found: Vec<(&str, Zeroizing<String>)> = Vec::new();
    for (name, value, _) in assignments(text) {
        // The last one counts, as everywhere.
        found.retain(|(known, _)| *known != name);
        found.push((name, value));
    }
    found
}

/// Every assignment with the lines that it takes up.
fn assignments(text: &str) -> Vec<(&str, Zeroizing<String>, Range<usize>)> {
    let mut found = Vec::new();
    let mut rest = text;
    while !rest.is_empty() {
        let at = text.len() - rest.len();
        let (line, after) = rest.split_once('\n').unwrap_or((rest, ""));
        rest = after;
        let line = line.trim();
        // Where the lines of the key end that begins here.
        let block = (line.contains(BEGIN) && !line.contains(END)).then(|| {
            let last = after.find(END).unwrap_or(after.len());
            let end = after[last..]
                .find('\n')
                .map_or(after.len(), |end| last + end);
            rest = after.get(end + 1..).unwrap_or("");
            text.len() - after.len() + end
        });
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
                let end = closing(&text[start..], quote)
                    .map(|end| start + end)
                    // A key may end with a line break inside its quotes.
                    .filter(|end| {
                        block.is_none_or(|block| {
                            *end <= block || text[block..*end].trim().is_empty()
                        })
                    });
                let Some(end) = end.or(block) else {
                    continue;
                };
                if text[end..].starts_with(quote) {
                    rest = text[end + 1..]
                        .split_once('\n')
                        .map_or("", |(_, after)| after);
                }
                let inner = &text[start..end];
                Zeroizing::new(match quote {
                    '"' => inner.replace("\\n", "\n").replace("\\\"", "\""),
                    _ => inner.to_owned(),
                })
            }
            None => {
                let start = value.as_ptr() as usize - text.as_ptr() as usize;
                let end = value.find(" #").unwrap_or(value.len());
                let value = block.map_or(&value[..end], |block| &text[start..block]);
                Zeroizing::new(value.trim().to_owned())
            }
        };
        // The end of a key in Base64, such as "Zm9vYg==", is no variable.
        if value.bytes().all(|c| c == b'=') && (!value.is_empty() || detect::may_be_key(name)) {
            continue;
        }
        found.push((name, value, at..text.len() - rest.len()));
    }
    found
}

/// The value as the usual readers of `.env` files take it literally.
pub fn quoted(value: &str) -> Result<Zeroizing<String>> {
    let value = Zeroizing::new(value.replace("\r\n", "\n"));
    let plain = |c: char| c.is_ascii_alphanumeric() || "_-./:+=@,".contains(c);
    let quote = if !value.is_empty() && value.chars().all(plain) {
        ""
    } else if !value.contains(['\'', '\r']) {
        // Nothing is replaced between single quotes.
        "'"
    } else if !value.contains(['"', '$', '`', '\\', '\r', '\n']) {
        "\""
    } else {
        bail!("This value cannot be written to a .env file so that every program reads it right")
    };
    let mut written = Zeroizing::new(String::with_capacity(value.len() + 2));
    for part in [quote, &value, quote] {
        written.push_str(part);
    }
    Ok(written)
}

/// The text with these variables set, everything else as it was. Also says which
/// of them were there before.
pub fn merge<'a>(
    text: &str,
    entries: &[(&'a str, &str)],
) -> Result<(Zeroizing<String>, Vec<&'a str>)> {
    let end_of_line = if text.contains("\r\n") { "\r\n" } else { "\n" };
    let found = assignments(text);
    let mut changes: Vec<(Range<usize>, Zeroizing<String>)> = Vec::new();
    let mut appended = Zeroizing::new(String::new());
    let mut replaced = Vec::new();
    for &(variable, value) in entries {
        let value = quoted(value)?;
        let mut line = Zeroizing::new(format!("{variable}={}{end_of_line}", value.as_str()));
        match found.iter().rev().find(|(name, ..)| *name == variable) {
            Some((_, _, span)) => {
                if text[span.clone()].trim_start().starts_with("export ") {
                    line.insert_str(0, "export ");
                }
                changes.push((span.clone(), line));
                replaced.push(variable);
            }
            None => appended.push_str(&line),
        }
    }
    changes.sort_by_key(|(span, _)| span.start);
    let mut written = Zeroizing::new(String::new());
    let mut at = 0;
    for (span, line) in &changes {
        written.push_str(&text[at..span.start]);
        written.push_str(line);
        at = span.end;
    }
    written.push_str(&text[at..]);
    if !appended.is_empty() {
        if !written.is_empty() && !written.ends_with('\n') {
            written.push_str(end_of_line);
        }
        written.push_str(&appended);
    }
    // What the readers see must be what was meant.
    let read = parse(&written);
    for &(variable, value) in entries {
        let value = value.replace("\r\n", "\n");
        ensure!(
            read.iter()
                .any(|(name, found)| *name == variable && **found == value),
            "Could not write {variable} into this file so that it reads back right"
        );
    }
    Ok((written, replaced))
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
    let name = variable
        .to_ascii_lowercase()
        .split('_')
        .filter(|word| !word.is_empty())
        .collect::<Vec<_>>()
        .join("-");
    let name = match prefix {
        Some(prefix) => format!("{prefix}-{name}"),
        None => name,
    };
    let name: String = name.chars().take(NAME_MAX).collect();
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
    fn a_key_over_several_lines_is_one_value() {
        let head = concat!("-----BEGIN ", "PRIVATE KEY-----");
        let key = format!("{head}\nMIIEaB3dE5\nZm9vYmFyQUJD==\n-----END PRIVATE KEY-----");
        for file in [
            format!("A=1\nPEM_KEY={key}\nB=2\n"),
            format!("A=1\nPEM_KEY=\"{key}\nB=2\n"),
            format!("A=1\nPEM_KEY=\"{key}\"\nB=\"2\"\n"),
            format!("A=1\nPEM_KEY=\"{key}\nB=\"2\"\n"),
        ] {
            let found = parse(&file);
            let names = found.iter().map(|(name, _)| *name).collect::<Vec<_>>();
            assert_eq!(names, ["A", "PEM_KEY", "B"], "{file}");
            assert_eq!(*found[1].1, key, "{file}");
        }
        // Without a variable, and never closed.
        for file in [
            format!("A=1\n{key}\n"),
            format!("A=1\n{head}\nZm9vYmFyQUJD==\n"),
            "A=1\naB3dE5gH7jK9mN2pQ4=\nZm9vYmFyQUJDZm9v==\n".into(),
        ] {
            let names = parse(&file)
                .iter()
                .map(|(name, _)| *name)
                .collect::<Vec<_>>();
            assert_eq!(names, ["A"], "{file}");
        }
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
        assert!(secret_name(Some(&"ü".repeat(30)), "A").is_err());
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

    #[test]
    fn sets_variables_and_leaves_the_rest_alone() {
        let pem = "-----BEGIN PRIVATE KEY-----\nMIIabc\n-----END PRIVATE KEY-----\n";
        let text = "# shop\nPORT=3000\nexport API_KEY=old # why\nKEY='-----BEGIN X-----\nold\n-----END X-----\n'\nLAST=1";
        let (written, replaced) = merge(
            text,
            &[
                ("API_KEY", "a b$c#d"),
                ("KEY", pem),
                ("NEW", "sk_test_Ab1Cd2"),
            ],
        )
        .unwrap();
        assert_eq!(replaced, ["API_KEY", "KEY"]);
        assert_eq!(
            written.as_str(),
            format!(
                "# shop\nPORT=3000\nexport API_KEY='a b$c#d'\nKEY='{pem}'\nLAST=1\nNEW=sk_test_Ab1Cd2\n"
            )
        );
        // Again, with the same outcome.
        let again = merge(&written, &[("KEY", pem)]).unwrap().0;
        assert_eq!(again.as_str(), written.as_str());
        assert_eq!(quoted("it's").unwrap().as_str(), "\"it's\"");
        assert!(quoted("it's $HOME").is_err());
        assert_eq!(
            merge("", &[("A", "12345678")]).unwrap().0.as_str(),
            "A=12345678\n"
        );
    }
}
