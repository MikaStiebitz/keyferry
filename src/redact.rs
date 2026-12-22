use std::{io::Read, sync::Arc};

use aho_corasick::{AhoCorasick, MatchKind};
use anyhow::{Result, anyhow};
use base64::{
    Engine,
    engine::general_purpose::{STANDARD, STANDARD_NO_PAD, URL_SAFE, URL_SAFE_NO_PAD},
};
use percent_encoding::{AsciiSet, NON_ALPHANUMERIC, percent_encode};
use zeroize::Zeroizing;

use crate::{detect, vault::Secret};

const INPUT_LIMIT: usize = 2 * 1024 * 1024;
const OUTPUT_LIMIT: usize = 100 * 1024;
/// Longest unknown secret that must not survive in part when output is cut off.
const GENERIC_GUARD: usize = 1024;
/// Every byte but the ones that never need escaping in a URL.
const URL_ESCAPED: &AsciiSet = &NON_ALPHANUMERIC
    .remove(b'-')
    .remove(b'_')
    .remove(b'.')
    .remove(b'~');

pub struct Redactor {
    known: Option<AhoCorasick>,
    names: Vec<String>,
    guard: usize,
}

impl Redactor {
    pub fn new(secrets: &[Arc<Secret>]) -> Result<Self> {
        Self::from_values(secrets.iter().map(|secret| {
            (
                secret.metadata.name.as_str(),
                secret.value.expose().as_bytes(),
            )
        }))
    }

    fn from_values<'a>(values: impl IntoIterator<Item = (&'a str, &'a [u8])>) -> Result<Self> {
        let mut patterns = Vec::new();
        let mut names = Vec::new();
        for (name, value) in values {
            if value.is_empty() {
                continue;
            }
            let mut add = |bytes: &[u8]| {
                if !bytes.is_empty() {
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
            add(Zeroizing::new(percent_encode(value, URL_ESCAPED).to_string()).as_bytes());
            if let Ok(text) = std::str::from_utf8(value) {
                let json = Zeroizing::new(serde_json::to_string(text)?);
                add(&json.as_bytes()[1..json.len() - 1]);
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
                    .map_err(|_| anyhow!("Schwärzung konnte nicht vorbereitet werden"))?,
            )
        };
        Ok(Self {
            known,
            names,
            guard,
        })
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

    pub fn finish(&self, captured: Captured) -> (String, bool) {
        let end = if captured.cut {
            captured.bytes.len().saturating_sub(self.guard)
        } else {
            captured.bytes.len()
        };
        let redacted = self.redact(&captured.bytes, end, OUTPUT_LIMIT);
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

pub struct Captured {
    bytes: Zeroizing<Vec<u8>>,
    cut: bool,
}

impl Captured {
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
        let (output, truncated) = redactor.finish(Captured {
            bytes: Zeroizing::new(bytes),
            cut: true,
        });
        assert!(truncated);
        assert_eq!(output, format!("prefix:{MASK}"));

        let mut bytes = vec![b'x'; INPUT_LIMIT - 4];
        bytes.extend_from_slice(VALUE);
        let captured = Captured::read(bytes.as_slice()).unwrap();
        assert!(captured.cut);
        let (_, truncated) = redactor.finish(captured);
        assert!(truncated);

        let chars = "€".repeat(OUTPUT_LIMIT / 3 + 1);
        let (output, truncated) = redactor.finish(Captured::read(chars.as_bytes()).unwrap());
        assert!(truncated);
        assert_eq!(output.len(), OUTPUT_LIMIT - 1);
    }
}
