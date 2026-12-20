use std::fmt::Write as _;

use serde_yaml_ng::{Mapping, Value};
use skillharbor_core::manifest::Permissions;

use crate::FormatError;

pub(crate) const MISSING_FRONTMATTER: &str =
    "missing YAML frontmatter (file must start with `---`)";
pub(crate) const UNTERMINATED_FRONTMATTER: &str = "unterminated YAML frontmatter";

/// Splits off the leading `---` delimited YAML block. Returns `(frontmatter, body)`.
pub(crate) fn split_frontmatter(input: &str) -> Result<(&str, &str), &'static str> {
    let text = input.strip_prefix('\u{feff}').unwrap_or(input);
    let mut lines = text.split_inclusive('\n');
    let first = lines.next().ok_or(MISSING_FRONTMATTER)?;
    if first.trim_end_matches(['\r', '\n']).trim() != "---" {
        return Err(MISSING_FRONTMATTER);
    }
    let mut consumed = first.len();
    for line in lines {
        let line_start = consumed;
        consumed += line.len();
        if line.trim_end_matches(['\r', '\n']).trim() == "---" {
            return Ok((&text[first.len()..line_start], &text[consumed..]));
        }
    }
    Err(UNTERMINATED_FRONTMATTER)
}

pub(crate) fn parse_mapping(frontmatter: &str) -> Result<Mapping, FormatError> {
    let value: Value = serde_yaml_ng::from_str(frontmatter)?;
    match value {
        Value::Mapping(map) => Ok(map),
        _ => Err(FormatError::Manifest(
            "frontmatter must be a YAML mapping".into(),
        )),
    }
}

pub(crate) fn format_error_message(err: &FormatError) -> String {
    match err {
        FormatError::Manifest(message) | FormatError::Invalid(message) => message.clone(),
        other => other.to_string(),
    }
}

/// Splits a free-form string list: comma-separated when commas exist, else whitespace.
pub(crate) fn split_list_string(input: &str) -> Vec<String> {
    if input.contains(',') {
        input
            .split(',')
            .map(str::trim)
            .filter(|part| !part.is_empty())
            .map(ToString::to_string)
            .collect()
    } else {
        input.split_whitespace().map(ToString::to_string).collect()
    }
}

/// Double-quoted YAML scalar with escaping.
pub(crate) fn quote(input: &str) -> String {
    let mut out = String::with_capacity(input.len() + 2);
    out.push('"');
    for c in input.chars() {
        match c {
            '"' => out.push_str("\\\""),
            '\\' => out.push_str("\\\\"),
            '\n' => out.push_str("\\n"),
            '\r' => out.push_str("\\r"),
            '\t' => out.push_str("\\t"),
            c if c.is_control() => {
                let _ = write!(out, "\\u{:04x}", c as u32);
            }
            c => out.push(c),
        }
    }
    out.push('"');
    out
}

pub(crate) fn emit_list(out: &mut String, key: &str, indent: &str, items: &[String]) {
    if items.is_empty() {
        let _ = writeln!(out, "{indent}{key}: []");
    } else {
        let _ = writeln!(out, "{indent}{key}:");
        for item in items {
            let _ = writeln!(out, "{indent}  - {}", quote(item));
        }
    }
}

pub(crate) fn emit_permissions(out: &mut String, permissions: &Permissions) {
    out.push_str("permissions:\n");
    let _ = writeln!(out, "  network: {}", permissions.network);
    emit_list(out, "exec", "  ", &permissions.exec);
    emit_list(out, "fs", "  ", &permissions.fs);
}
