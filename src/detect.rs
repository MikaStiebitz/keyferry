//! Recognises secrets that are not in the vault, by the shape vendors give
//! their tokens and by high-entropy values assigned to telling names.

use std::{ops::Range, sync::LazyLock};

use regex::bytes::{Regex, RegexSet};

const RULES: &[(&str, &str)] = &[
    (
        "github",
        r"github_pat_[A-Za-z0-9_]{20,255}|gh[pousr]_[A-Za-z0-9]{20,255}",
    ),
    (
        "gitlab",
        r"gl(?:pat|dt|rt|cbt|ptt|ft|soat)-[A-Za-z0-9_\-.]{20,300}",
    ),
    ("anthropic", r"sk-ant-[A-Za-z0-9_\-]{20,}"),
    ("openrouter", r"sk-or-v1-[0-9a-f]{64}"),
    (
        "openai",
        r"sk-(?:proj|svcacct|admin)-[A-Za-z0-9_\-]{20,}|sk-[A-Za-z0-9]{40,}",
    ),
    ("stripe-live", r"[sr]k_live_[A-Za-z0-9]{10,}"),
    ("stripe-test", r"[sr]k_test_[A-Za-z0-9]{10,}"),
    ("stripe-webhook", r"whsec_[A-Za-z0-9+/=]{24,}"),
    ("aws", r"(?:AKIA|ASIA)[A-Z2-7]{16}\b"),
    (
        "google",
        r"AIza[A-Za-z0-9_\-]{35}|GOCSPX-[A-Za-z0-9_\-]{28}|ya29\.[A-Za-z0-9_\-]{20,}",
    ),
    (
        "slack",
        r"xox[abeoprs]-[A-Za-z0-9\-]{10,}|xapp-\d-[A-Za-z0-9\-]{10,}|https://hooks\.slack\.com/services/[A-Za-z0-9/]{20,}",
    ),
    ("npm", r"npm_[A-Za-z0-9]{36}"),
    (
        "sendgrid",
        r"SG\.[A-Za-z0-9_\-]{16,32}\.[A-Za-z0-9_\-]{16,64}",
    ),
    ("huggingface", r"hf_[A-Za-z0-9]{30,}"),
    ("digitalocean", r"do[opr]_v1_[a-f0-9]{64}"),
    (
        "supabase",
        r"sbp_[a-f0-9]{40}|sb_secret_[A-Za-z0-9_\-]{20,}",
    ),
    ("shopify", r"shp(?:at|ca|pa|ss)_[a-fA-F0-9]{32}"),
    ("telegram", r"\d{8,10}:AA[A-Za-z0-9_\-]{33}"),
    ("twilio", r"SK[0-9a-f]{32}\b"),
    ("linear", r"lin_(?:api|oauth)_[A-Za-z0-9]{32,}"),
    ("notion", r"ntn_[A-Za-z0-9]{40,}|secret_[A-Za-z0-9]{43}\b"),
    ("figma", r"fig[du]_[A-Za-z0-9_\-]{36,}"),
    ("resend", r"re_[A-Za-z0-9]{8}_[A-Za-z0-9]{20,}"),
    ("posthog", r"ph[xr]_[A-Za-z0-9]{40,}"),
    ("sentry", r"sntr[yu]s_[A-Za-z0-9+/=_\-]{40,}"),
    ("groq", r"gsk_[A-Za-z0-9]{50,}"),
    ("replicate", r"r8_[A-Za-z0-9]{37}"),
    ("tailscale", r"tskey-[a-z]+-[A-Za-z0-9\-]{20,}"),
    (
        "jwt",
        r"eyJ[A-Za-z0-9_\-]{10,}\.eyJ[A-Za-z0-9_\-]{10,}\.[A-Za-z0-9_\-]{10,}",
    ),
    (
        "database-url",
        r#"[a-z][a-z0-9+]{2,20}://[^\s:/@"']{0,128}:[^\s@"']{6,256}@[^\s"']+"#,
    ),
];
// Not anchored on a word boundary; an unfinished block counts up to the end.
const PRIVATE_KEY: &str =
    r"-----BEGIN [A-Z ]{0,30}PRIVATE KEY-----(?s:.*?)(?:-----END [A-Z ]{0,30}PRIVATE KEY-----|\z)";

fn bounded(pattern: &str) -> String {
    format!(r"(?-u:\b(?:{pattern}))")
}

static ANY: LazyLock<Regex> = LazyLock::new(|| {
    let rules = RULES.iter().map(|(_, rule)| *rule).collect::<Vec<_>>();
    Regex::new(&format!("{}|{PRIVATE_KEY}", bounded(&rules.join("|")))).unwrap()
});
static EACH: LazyLock<RegexSet> = LazyLock::new(|| {
    let rules = RULES
        .iter()
        .map(|(_, rule)| bounded(rule))
        .chain([PRIVATE_KEY.to_owned()]);
    RegexSet::new(rules.map(|rule| format!(r"\A(?:{rule})\z"))).unwrap()
});
static ASSIGNED: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(
        r#"(?i-u)(?:api[_-]?key|secret|token|passw(?:or)?d|credential|private[_-]?key)[\w.\-]{0,40}["']?\s{0,3}(?:=>|[:=])\s{0,3}["']?([a-z0-9+/_\-.~=]{16,512})"#,
    )
    .unwrap()
});

fn label(bytes: &[u8]) -> Option<&'static str> {
    let index = EACH.matches(bytes).iter().next()?;
    Some(RULES.get(index).map_or("private-key", |(label, _)| label))
}

/// The provider whose format the whole value has.
pub fn identify(value: &str) -> Option<&'static str> {
    label(value.trim().as_bytes())
}

/// Everything in `input` that looks like a secret, in no particular order.
pub fn find(input: &[u8]) -> impl Iterator<Item = (Range<usize>, &'static str)> + '_ {
    let shaped = ANY
        .find_iter(input)
        .map(|hit| (hit.range(), label(hit.as_bytes()).unwrap_or("secret")));
    let assigned = ASSIGNED
        .captures_iter(input)
        .filter_map(|captures| captures.get(1))
        .filter(|value| looks_random(value.as_bytes()))
        .map(|value| (value.range(), "secret"));
    shaped.chain(assigned)
}

fn looks_random(value: &[u8]) -> bool {
    if value[0] == b'/'
        || !value.iter().any(u8::is_ascii_digit)
        || !value.iter().any(u8::is_ascii_alphabetic)
    {
        return false;
    }
    let mut counts = [0_u32; 256];
    value.iter().for_each(|&byte| counts[byte as usize] += 1);
    let length = value.len() as f64;
    let entropy: f64 = counts
        .iter()
        .filter(|&&count| count > 0)
        .map(|&count| {
            let share = f64::from(count) / length;
            -share * share.log2()
        })
        .sum();
    entropy >= 3.5
}

#[cfg(test)]
mod tests {
    use super::*;

    fn samples() -> Vec<(&'static str, String)> {
        let x = |n: usize| "aB3dE5gH7jK9".chars().cycle().take(n).collect::<String>();
        let h = |n: usize| "0a1b2c3d4e5f".chars().cycle().take(n).collect::<String>();
        vec![
            ("github", format!("github_pat_{}_{}", x(22), x(59))),
            ("github", format!("ghs_{}", x(36))),
            ("gitlab", format!("glpat-{}", x(20))),
            ("anthropic", format!("sk-ant-api03-{}", x(90))),
            ("openrouter", format!("sk-or-v1-{}", h(64))),
            ("openai", format!("sk-proj-{}", x(80))),
            ("stripe-live", format!("sk_live_{}", x(24))),
            ("stripe-test", format!("rk_test_{}", x(24))),
            ("stripe-webhook", format!("whsec_{}", x(32))),
            ("aws", "AKIA".to_owned() + "ABCDEFGH234567XY"),
            ("google", format!("AIza{}", x(35))),
            ("slack", format!("xoxb-{}-{}", 1234567890, x(24))),
            ("npm", format!("npm_{}", x(36))),
            ("sendgrid", format!("SG.{}.{}", x(22), x(43))),
            ("supabase", format!("sbp_{}", h(40))),
            ("telegram", format!("123456789:AA{}", x(33))),
            ("linear", format!("lin_api_{}", x(40))),
            ("jwt", format!("eyJ{}.eyJ{}.{}", x(20), x(40), x(43))),
            (
                "database-url",
                format!("postgres://app:{}@db.example.com:5432/main", x(16)),
            ),
            (
                "private-key",
                format!(
                    "-----BEGIN OPENSSH PRIVATE KEY-----\n{}\n-----END OPENSSH PRIVATE KEY-----",
                    x(70)
                ),
            ),
        ]
    }

    #[test]
    fn identifies_and_finds_every_format() {
        for (provider, value) in samples() {
            assert_eq!(identify(&value), Some(provider), "{provider}");
            assert_eq!(identify(&format!(" {value}\n")), Some(provider));
            let text = format!("vorher {value} nachher");
            assert!(
                find(text.as_bytes())
                    .any(|(range, label)| label == provider && range == (7..7 + value.len())),
                "{provider}"
            );
        }
    }

    #[test]
    fn finds_assigned_values_only_when_random() {
        let hits = |text: &str| find(text.as_bytes()).count();
        assert_eq!(hits("DEPLOY_TOKEN=q8Zr2Lx9Vb4Nw7Tk1Ys6"), 1);
        assert_eq!(hits(r#"{"client_secret": "q8Zr2Lx9Vb4Nw7Tk1Ys6"}"#), 1);
        for harmless in [
            "token_file=/Users/me/project-2/token.txt",
            "secret: changemechangeme",
            "commit 9fceb02d0ae598e95dc970b74767f19372d61af8",
            "sha256: e3b0c44298fc1c149afbf4c8996fb92427ae41e4649b934ca495991b7852b855",
            "https://github.com/settings/personal-access-tokens/new",
            "task-ant-farm und sk-kurz",
        ] {
            assert_eq!(hits(harmless), 0, "{harmless}");
        }
    }

    #[test]
    fn unfinished_private_key_is_covered() {
        let text = b"x\n-----BEGIN PRIVATE KEY-----\nMIIEvQ";
        assert_eq!(find(text).next(), Some((2..text.len(), "private-key")));
    }
}
