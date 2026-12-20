use std::sync::LazyLock;

use regex::Regex;

struct Rule {
    kind: &'static str,
    re: Regex,
}

static RULES: LazyLock<Vec<Rule>> = LazyLock::new(|| {
    let pairs: &[(&str, &str)] = &[
        ("openai-key", r"sk-[A-Za-z0-9_\-]{16,}"),
        ("github-token", r"gh[pousr]_[A-Za-z0-9]{20,}"),
        ("github-pat", r"github_pat_[A-Za-z0-9_]{20,}"),
        ("aws-key", r"AKIA[0-9A-Z]{16}"),
        ("slack-token", r"xox[baprs]-[A-Za-z0-9\-]{10,}"),
        (
            "jwt",
            r"eyJ[A-Za-z0-9_\-]{8,}\.eyJ[A-Za-z0-9_\-]{8,}\.[A-Za-z0-9_\-]{8,}",
        ),
        ("private-key", r"-----BEGIN [A-Z ]*PRIVATE KEY-----"),
        ("bearer", r"(?i)Bearer\s+[A-Za-z0-9\-._~+/]{16,}=*"),
    ];
    pairs
        .iter()
        .filter_map(|(kind, pattern)| Regex::new(pattern).ok().map(|re| Rule { kind, re }))
        .collect()
});

/// Replace secret-looking substrings with `[REDACTED:<kind>]`.
pub fn redact(input: &str) -> String {
    let mut out = input.to_string();
    for rule in RULES.iter() {
        let replacement = format!("[REDACTED:{}]", rule.kind);
        out = rule.re.replace_all(&out, replacement.as_str()).into_owned();
    }
    out
}

/// Recursively redact all string values in a JSON value (object keys untouched).
pub fn redact_json(value: &serde_json::Value) -> serde_json::Value {
    match value {
        serde_json::Value::String(s) => serde_json::Value::String(redact(s)),
        serde_json::Value::Array(items) => {
            serde_json::Value::Array(items.iter().map(redact_json).collect())
        }
        serde_json::Value::Object(map) => {
            let mut out = serde_json::Map::with_capacity(map.len());
            for (k, v) in map {
                out.insert(k.clone(), redact_json(v));
            }
            serde_json::Value::Object(out)
        }
        other => other.clone(),
    }
}
