use std::{collections::HashSet, io::Read, sync::Arc};

use aho_corasick::{AhoCorasick, MatchKind};
use anyhow::{Result, anyhow};
use base64::{
    Engine,
    engine::general_purpose::{STANDARD, STANDARD_NO_PAD, URL_SAFE, URL_SAFE_NO_PAD},
};
use percent_encoding::{AsciiSet, NON_ALPHANUMERIC, percent_decode_str, percent_encode};
use sha2::{Digest, Sha256};
use zeroize::Zeroizing;

use crate::{detect, vault::Secret};

const INPUT_LIMIT: usize = 2 * 1024 * 1024;
const OUTPUT_LIMIT: usize = 100 * 1024;
/// Longest unknown secret that must not survive in part when output is cut off.
const GENERIC_GUARD: usize = 1024;
/// Shortest beginning of a secret at the end of the output that gets masked.
const PARTIAL_MIN: usize = 8;
/// Shortest password inside a connection address that gets its own pattern.
const PASSWORD_MIN: usize = 6;

/// Every byte but the ones that never need escaping in a URL.
const UNRESERVED: &AsciiSet = &NON_ALPHANUMERIC
    .remove(b'-')
    .remove(b'_')
    .remove(b'.')
    .remove(b'~');
/// Python's `urllib.parse.quote`.
const PATH: &AsciiSet = &UNRESERVED.remove(b'/');
/// JavaScript's `encodeURIComponent`.
const COMPONENT: &AsciiSet = &UNRESERVED
    .remove(b'!')
    .remove(b'*')
    .remove(b'\'')
    .remove(b'(')
    .remove(b')');
/// HTML forms and `URLSearchParams`.
const FORM: &AsciiSet = &NON_ALPHANUMERIC
    .remove(b'-')
    .remove(b'_')
    .remove(b'.')
    .remove(b'*');

type Pattern = Zeroizing<Vec<u8>>;

fn url_forms(value: &[u8]) -> Vec<Pattern> {
    let mut forms = Vec::new();
    for set in [UNRESERVED, PATH, COMPONENT, FORM] {
        let upper = Zeroizing::new(percent_encode(value, set).to_string());
        let mut lower = Zeroizing::new(upper.as_bytes().to_vec());
        let mut index = 0;
        while index < lower.len() {
            if lower[index] == b'%' {
                lower[index + 1..index + 3].make_ascii_lowercase();
                index += 2;
            }
            index += 1;
        }
        for form in [Zeroizing::new(upper.as_bytes().to_vec()), lower] {
            if form.windows(3).any(|part| part == b"%20") {
                let text = Zeroizing::new(String::from_utf8_lossy(&form).replace("%20", "+"));
                forms.push(Zeroizing::new(text.as_bytes().to_vec()));
            }
            forms.push(form);
        }
    }
    forms
}

/// Encoders differ in three habits: escape everything beyond ASCII, escape
/// the characters HTML cares about, escape the slash.
fn json_forms(text: &str) -> Result<Vec<Pattern>> {
    let plain = Zeroizing::new(serde_json::to_string(text)?);
    let plain = &plain[1..plain.len() - 1];
    Ok((0..8)
        .map(|habits| {
            let mut form = Zeroizing::new(String::with_capacity(plain.len() * 6));
            for char in plain.chars() {
                if (habits & 1 != 0 && !char.is_ascii())
                    || (habits & 2 != 0 && matches!(char, '<' | '>' | '&'))
                {
                    for unit in char.encode_utf16(&mut [0; 2]) {
                        form.push_str(&format!("\\u{unit:04x}"));
                    }
                } else {
                    if habits & 4 != 0 && char == '/' {
                        form.push('\\');
                    }
                    form.push(char);
                }
            }
            Zeroizing::new(form.as_bytes().to_vec())
        })
        .collect())
}

/// The password in `scheme://user:password@host`, as written and decoded.
/// Programs that parse the address print it on its own.
fn address_password(value: &[u8]) -> Vec<Pattern> {
    let password = std::str::from_utf8(value).ok().and_then(|text| {
        let rest = text.split_once("://")?.1;
        let authority = rest.split(['/', '?', '#']).next()?;
        Some(authority.rsplit_once('@')?.0.split_once(':')?.1)
    });
    password
        .into_iter()
        .flat_map(|password| {
            [
                Zeroizing::new(password.as_bytes().to_vec()),
                Zeroizing::new(percent_decode_str(password).collect()),
            ]
        })
        .filter(|password| password.len() >= PASSWORD_MIN)
        .collect()
}

pub struct Redactor {
    known: Option<AhoCorasick>,
    patterns: Vec<Pattern>,
    names: Vec<String>,
    guard: usize,
}

impl Redactor {
    pub fn new<'a>(secrets: impl IntoIterator<Item = &'a Arc<Secret>>) -> Result<Self> {
        Self::with(secrets, &[])
    }

    /// Also knows values that are in no vault, such as those in the output of a command.
    pub fn with<'a>(
        secrets: impl IntoIterator<Item = &'a Arc<Secret>>,
        values: &'a [Zeroizing<String>],
    ) -> Result<Self> {
        // A reference is not the secret it points to.
        let stored = secrets
            .into_iter()
            .filter(|secret| secret.metadata.source.is_none());
        let stored = stored.map(|secret| {
            (
                secret.metadata.name.as_str(),
                secret.value.expose().as_bytes(),
            )
        });
        Self::from_values(stored.chain(values.iter().map(|value| ("output", value.as_bytes()))))
    }

    fn from_values<'a>(values: impl IntoIterator<Item = (&'a str, &'a [u8])>) -> Result<Self> {
        let mut parts: Vec<(&str, Pattern)> = Vec::new();
        for (name, value) in values {
            parts.push((name, Zeroizing::new(value.to_vec())));
            parts.extend(address_password(value).into_iter().map(|part| (name, part)));
        }
        let mut seen = HashSet::new();
        let mut patterns = Vec::new();
        let mut names = Vec::new();
        for (name, value) in &parts {
            let value = value.as_slice();
            if value.is_empty() {
                continue;
            }
            let mut add = |bytes: &[u8]| {
                if !bytes.is_empty() && seen.insert(Sha256::digest(bytes)) {
                    patterns.push(Zeroizing::new(bytes.to_vec()));
                    names.push(format!("[keyferry:{name}]"));
                }
            };
            add(value);
            // Keys in PEM format are often printed line by line.
            for line in value.split(|&byte| byte == b'\n') {
                let line = line.trim_ascii();
                if line.len() >= 16 && line.len() < value.len() && !line.starts_with(b"-----") {
                    add(line);
                }
            }
            url_forms(value).iter().for_each(|form| add(form));
            if let Ok(text) = std::str::from_utf8(value) {
                json_forms(text)?.iter().for_each(|form| add(form));
            }
            for (padded, unpadded) in [(STANDARD, STANDARD_NO_PAD), (URL_SAFE, URL_SAFE_NO_PAD)] {
                add(Zeroizing::new(padded.encode(value)).as_bytes());
                add(Zeroizing::new(unpadded.encode(value)).as_bytes());
                for prefix in 0_usize..3 {
                    let mut shifted = Zeroizing::new(Vec::with_capacity(prefix + value.len()));
                    shifted.resize(prefix, 0);
                    shifted.extend_from_slice(value);
                    let encoded = Zeroizing::new(unpadded.encode(&*shifted));
                    // A sextet is stable only if all six of its bits come from the value.
                    let start = (prefix * 8).div_ceil(6);
                    let end = (prefix + value.len()) * 8 / 6;
                    if start < end {
                        add(&encoded.as_bytes()[start..end]);
                    }
                }
            }
            for encoded in [hex::encode(value), hex::encode_upper(value)] {
                let encoded = Zeroizing::new(encoded);
                add(encoded.as_bytes());
                let mut percent = Zeroizing::new(Vec::with_capacity(value.len() * 3));
                let mut json = Zeroizing::new(Vec::with_capacity(value.len() * 6));
                for byte in encoded.as_bytes().as_chunks::<2>().0 {
                    percent.push(b'%');
                    percent.extend_from_slice(byte);
                    json.extend_from_slice(br"\u00");
                    json.extend_from_slice(byte);
                }
                add(&percent);
                add(&json);
            }
        }
        let guard = patterns
            .iter()
            .map(|pattern| pattern.len())
            .max()
            .unwrap_or(0)
            .max(GENERIC_GUARD);
        let known = if patterns.is_empty() {
            None
        } else {
            Some(
                AhoCorasick::builder()
                    .match_kind(MatchKind::LeftmostLongest)
                    .build(patterns.iter().map(|pattern| pattern.as_slice()))
                    .map_err(|_| anyhow!("Could not prepare the redaction"))?,
            )
        };
        Ok(Self {
            known,
            patterns,
            names,
            guard,
        })
    }

    /// Where the output ends in the middle of a known secret, because the
    /// program was stopped while it was writing.
    fn partial(&self, input: &[u8]) -> Option<(usize, &str)> {
        self.patterns
            .iter()
            .zip(&self.names)
            .filter_map(|(pattern, name)| {
                let longest = input.len().min(pattern.len().saturating_sub(1));
                (PARTIAL_MIN..=longest)
                    .rev()
                    .find(|&length| input.ends_with(&pattern[..length]))
                    .map(|length| (input.len() - length, name.as_str()))
            })
            .min_by_key(|(start, _)| *start)
    }

    fn redact(&self, input: &[u8], end: usize, limit: usize) -> Vec<u8> {
        let known = self
            .known
            .iter()
            .flat_map(|matcher| matcher.find_iter(input));
        let mut output = Vec::new();
        let mut position = 0;
        for hit in known {
            if hit.start() >= end {
                break;
            }
            redact_generic(
                &mut output,
                &input[position..hit.start()],
                hit.start() - position,
            );
            output.extend_from_slice(self.names[hit.pattern().as_usize()].as_bytes());
            position = hit.end();
            if position >= end || output.len() > limit {
                return output;
            }
        }
        redact_generic(&mut output, &input[position..], end - position);
        output
    }

    pub fn text(&self, input: &str) -> String {
        String::from_utf8_lossy(&self.redact(input.as_bytes(), input.len(), usize::MAX))
            .into_owned()
    }

    pub fn finish(&self, captured: &Captured) -> (String, bool) {
        let (end, rest) = if captured.cut {
            (captured.bytes.len().saturating_sub(self.guard), "")
        } else {
            self.partial(&captured.bytes)
                .unwrap_or((captured.bytes.len(), ""))
        };
        let mut redacted = self.redact(&captured.bytes, end, OUTPUT_LIMIT);
        redacted.extend_from_slice(rest.as_bytes());
        let mut output = String::from_utf8_lossy(&redacted).into_owned();
        let truncated = captured.cut || output.len() > OUTPUT_LIMIT;
        output.truncate(output.floor_char_boundary(OUTPUT_LIMIT.min(output.len())));
        (output, truncated)
    }
}

fn redact_generic(output: &mut Vec<u8>, input: &[u8], end: usize) {
    let mut hits = detect::find(input).collect::<Vec<_>>();
    hits.sort_unstable_by_key(|(range, _)| range.start);
    let mut position = 0;
    for (range, label) in hits {
        if range.start >= end {
            break;
        }
        if range.start >= position {
            output.extend_from_slice(&input[position..range.start]);
            output.extend_from_slice(format!("[keyferry:redacted {label}]").as_bytes());
        }
        position = position.max(range.end);
        if position >= end {
            return;
        }
    }
    output.extend_from_slice(&input[position..end]);
}

#[derive(Default)]
pub struct Captured {
    bytes: Zeroizing<Vec<u8>>,
    cut: bool,
}

impl Captured {
    /// All of it, unless it was cut off.
    pub fn whole(&self) -> Option<&[u8]> {
        (!self.cut).then_some(&self.bytes)
    }

    pub fn read(mut source: impl Read) -> std::io::Result<Self> {
        let mut bytes = Zeroizing::new(Vec::with_capacity(INPUT_LIMIT));
        let mut chunk = Zeroizing::new([0; 8192]);
        let mut cut = false;
        loop {
            let read = source.read(&mut *chunk)?;
            if read == 0 {
                break;
            }
            let keep = read.min(INPUT_LIMIT - bytes.len());
            bytes.extend_from_slice(&chunk[..keep]);
            cut |= keep < read;
        }
        Ok(Self { bytes, cut })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const VALUE: &[u8] = b"AA?AA>secret-token?!";
    const MASK: &str = "[keyferry:test]";

    #[test]
    fn every_encoding() {
        let redactor = Redactor::from_values([("test", VALUE)]).unwrap();
        let lower = hex::encode(VALUE);
        let upper = hex::encode_upper(VALUE);
        for input in [
            String::from_utf8(VALUE.to_vec()).unwrap(),
            STANDARD.encode(VALUE),
            URL_SAFE.encode(VALUE),
            STANDARD_NO_PAD.encode(VALUE),
            URL_SAFE_NO_PAD.encode(VALUE),
            lower.clone(),
            upper.clone(),
            format!(
                "%{}",
                lower
                    .as_bytes()
                    .as_chunks::<2>()
                    .0
                    .iter()
                    .map(|p| std::str::from_utf8(p).unwrap())
                    .collect::<Vec<_>>()
                    .join("%")
            ),
            format!(
                "%{}",
                upper
                    .as_bytes()
                    .as_chunks::<2>()
                    .0
                    .iter()
                    .map(|p| std::str::from_utf8(p).unwrap())
                    .collect::<Vec<_>>()
                    .join("%")
            ),
            lower
                .as_bytes()
                .as_chunks::<2>()
                .0
                .iter()
                .map(|p| format!("\\u00{}", std::str::from_utf8(p).unwrap()))
                .collect(),
            upper
                .as_bytes()
                .as_chunks::<2>()
                .0
                .iter()
                .map(|p| format!("\\u00{}", std::str::from_utf8(p).unwrap()))
                .collect(),
        ] {
            assert_eq!(
                redactor.redact(input.as_bytes(), input.len(), OUTPUT_LIMIT),
                MASK.as_bytes()
            );
        }
        let generic = b"ghp_abcdefghijklmnopqrstuvwxyz";
        assert_eq!(
            redactor.redact(generic, generic.len(), OUTPUT_LIMIT),
            b"[keyferry:redacted github]"
        );
        let overlapping = b"API_TOKEN=ghp_abcdefghijklmnopqrstuvwxyz123 ok";
        assert_eq!(
            redactor.redact(overlapping, overlapping.len(), OUTPUT_LIMIT),
            b"API_TOKEN=[keyferry:redacted github] ok"
        );
    }

    #[test]
    fn values_with_several_lines_and_symbols() {
        let key = "-----BEGIN KEY-----\nQUJDREVGR0hJSktMTU5PUA\nUVJTVFVWV1hZWjAxMjM0NQ\n-----END KEY-----";
        let password = r#"pa ss"w/ö?rd"#;
        let redactor =
            Redactor::from_values([("key", key.as_bytes()), ("test", password.as_bytes())])
                .unwrap();
        assert_eq!(redactor.text(key), "[keyferry:key]");
        assert_eq!(
            redactor.text("> UVJTVFVWV1hZWjAxMjM0NQ"),
            "> [keyferry:key]"
        );
        assert_eq!(
            redactor.text(&format!("{}", serde_json::json!(password))),
            format!("\"{MASK}\"")
        );
        assert_eq!(redactor.text("pa%20ss%22w%2F%C3%B6%3Frd"), MASK);
    }

    #[test]
    fn habits_of_other_encoders() {
        for (value, printed) in [
            ("pa!ss/wd-2024", "pa!ss%2Fwd-2024"),
            ("pa!ss/wd-2024", "pa!ss%2fwd-2024"),
            ("ab/cd+ef-2024", "ab/cd%2Bef-2024"),
            ("ab cd~ef/2024", "ab+cd%7Eef%2F2024"),
            ("pässwort-2024", r"p\u00e4sswort-2024"),
            ("pa&sswort-2024", r"pa\u0026sswort-2024"),
            ("ab/cd-ef-2024", r"ab\/cd-ef-2024"),
            ("ä/😀-ef-2024", r"\u00e4\/\ud83d\ude00-ef-2024"),
        ] {
            let redactor = Redactor::from_values([("test", value.as_bytes())]).unwrap();
            assert_eq!(redactor.text(printed), MASK, "{printed}");
        }
    }

    #[test]
    fn password_inside_an_address() {
        let redactor = Redactor::from_values([(
            "test",
            b"postgres://app:S3cr%40tPw9@db.example.com/main".as_slice(),
        )])
        .unwrap();
        assert_eq!(
            redactor.text("password: 'S3cr@tPw9', raw: 'S3cr%40tPw9', host: db.example.com"),
            format!("password: '{MASK}', raw: '{MASK}', host: db.example.com")
        );
        for harmless in ["https://example.com/a:b@c", "app:pw", "x://user@host"] {
            assert!(address_password(harmless.as_bytes()).is_empty());
        }
    }

    #[test]
    fn output_that_stops_inside_a_secret() {
        let redactor = Redactor::from_values([("test", VALUE)]).unwrap();
        let finish = |text: &[u8]| {
            redactor
                .finish(&Captured {
                    bytes: Zeroizing::new(text.to_vec()),
                    cut: false,
                })
                .0
        };
        for length in PARTIAL_MIN..=VALUE.len() {
            let text = [b"value ", &VALUE[..length]].concat();
            assert_eq!(finish(&text), format!("value {MASK}"));
        }
        assert_eq!(finish(b"value AA?"), "value AA?");
        // The whole secret ends with its own beginning.
        let twice = Redactor::from_values([("test", b"abcdefgh-abcdefgh".as_slice())]).unwrap();
        assert!(!twice.text("abcdefgh-abcdefgh").contains("abc"));
    }

    #[test]
    fn base64_alignment_in_larger_values() {
        let redactor = Redactor::from_values([("test", VALUE)]).unwrap();
        for engine in [STANDARD, URL_SAFE] {
            for prefix in [b"abc".as_slice(), b"abcd", b"abcde"] {
                let input = engine.encode([prefix, VALUE, b"suffix"].concat());
                let start = (prefix.len() * 8).div_ceil(6);
                let end = (prefix.len() + VALUE.len()) * 8 / 6;
                let output = redactor.redact(input.as_bytes(), input.len(), OUTPUT_LIMIT);
                assert_eq!(
                    output,
                    format!("{}{MASK}{}", &input[..start], &input[end..]).as_bytes()
                );
            }
        }
    }

    #[test]
    fn cut_never_creates_partial_match() {
        let redactor = Redactor::from_values([("test", VALUE)]).unwrap();
        let mut bytes = Vec::from(b"prefix:".as_slice());
        bytes.extend_from_slice(VALUE);
        bytes.resize(8 + redactor.guard, b'.');
        let (output, truncated) = redactor.finish(&Captured {
            bytes: Zeroizing::new(bytes),
            cut: true,
        });
        assert!(truncated);
        assert_eq!(output, format!("prefix:{MASK}"));

        let mut bytes = vec![b'x'; INPUT_LIMIT - 4];
        bytes.extend_from_slice(VALUE);
        let captured = Captured::read(bytes.as_slice()).unwrap();
        assert!(captured.cut);
        let (_, truncated) = redactor.finish(&captured);
        assert!(truncated);

        let chars = "€".repeat(OUTPUT_LIMIT / 3 + 1);
        let (output, truncated) = redactor.finish(&Captured::read(chars.as_bytes()).unwrap());
        assert!(truncated);
        assert_eq!(output.len(), OUTPUT_LIMIT - 1);
    }
}
