use std::path::Path;

use serde_yaml_ng::Value;
use skillharbor_core::manifest::{MAX_DESC_LEN, MAX_NAME_LEN};

use crate::yaml::{format_error_message, parse_mapping, split_frontmatter, split_list_string};
use crate::{resolve_skill_file, FormatError, LintIssue, LintReport, Severity};

const INVALID_NAME: &str = "<invalid>";

fn issue(severity: Severity, field: &str, message: impl Into<String>) -> LintIssue {
    LintIssue {
        severity,
        field: field.to_string(),
        message: message.into(),
    }
}

fn is_kebab_case(name: &str) -> bool {
    !name.is_empty()
        && !name.starts_with('-')
        && !name.ends_with('-')
        && !name.contains("--")
        && name
            .chars()
            .all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || c == '-')
}

fn lenient_list(value: &Value) -> Option<Vec<String>> {
    match value {
        Value::String(s) => Some(split_list_string(s)),
        Value::Sequence(seq) => Some(
            seq.iter()
                .filter_map(|item| match item {
                    Value::String(s) => {
                        let trimmed = s.trim();
                        (!trimmed.is_empty()).then(|| trimmed.to_string())
                    }
                    _ => None,
                })
                .collect(),
        ),
        _ => None,
    }
}

fn failed(field: &str, message: impl Into<String>) -> LintReport {
    LintReport {
        name: INVALID_NAME.to_string(),
        conforms: false,
        issues: vec![issue(Severity::Error, field, message)],
    }
}

pub fn lint_str(markdown: &str) -> LintReport {
    let mut errors: Vec<LintIssue> = Vec::new();
    let mut warnings: Vec<LintIssue> = Vec::new();
    let mut report_name = INVALID_NAME.to_string();

    let (frontmatter, body) = match split_frontmatter(markdown) {
        Ok(parts) => parts,
        Err(message) => return failed("frontmatter", message),
    };
    let map = match parse_mapping(frontmatter) {
        Ok(map) => map,
        Err(err) => return failed("frontmatter", format_error_message(&err)),
    };

    match map.get("name") {
        Some(Value::String(raw)) if !raw.trim().is_empty() => {
            let name = raw.trim();
            report_name = name.to_string();
            let len = name.chars().count();
            if len > MAX_NAME_LEN {
                errors.push(issue(
                    Severity::Error,
                    "name",
                    format!("`name` exceeds {MAX_NAME_LEN} characters ({len})"),
                ));
            }
            if !is_kebab_case(name) {
                errors.push(issue(
                    Severity::Error,
                    "name",
                    format!(
                        "`name` must be kebab-case (lowercase a-z, 0-9, single hyphens): {name}"
                    ),
                ));
            }
        }
        Some(Value::Null) | Some(Value::String(_)) | None => {
            errors.push(issue(Severity::Error, "name", "missing or empty `name`"));
        }
        Some(_) => errors.push(issue(Severity::Error, "name", "`name` must be a string")),
    }

    match map.get("description") {
        Some(Value::String(raw)) => {
            let description = raw.trim();
            if description.is_empty() {
                errors.push(issue(
                    Severity::Error,
                    "description",
                    "missing or empty `description`",
                ));
            } else {
                let len = description.chars().count();
                if len > MAX_DESC_LEN {
                    errors.push(issue(
                        Severity::Error,
                        "description",
                        format!("`description` exceeds {MAX_DESC_LEN} characters ({len})"),
                    ));
                } else if len < 20 {
                    warnings.push(issue(
                        Severity::Warning,
                        "description",
                        format!(
                            "`description` is shorter than 20 characters ({len}); too vague to route on"
                        ),
                    ));
                }
                if description.contains('\n') {
                    warnings.push(issue(
                        Severity::Warning,
                        "description",
                        "`description` contains newlines; should be a single line",
                    ));
                }
            }
        }
        Some(Value::Null) | None => errors.push(issue(
            Severity::Error,
            "description",
            "missing or empty `description`",
        )),
        Some(_) => errors.push(issue(
            Severity::Error,
            "description",
            "`description` must be a string",
        )),
    }

    match map.get("version") {
        Some(Value::String(s)) if !s.trim().is_empty() => {}
        Some(Value::Number(_)) => {}
        _ => warnings.push(issue(
            Severity::Warning,
            "version",
            "missing `version` (recommended semver-like \"0.1.0\")",
        )),
    }

    match map.get("license") {
        Some(Value::String(s)) if !s.trim().is_empty() => {}
        _ => warnings.push(issue(Severity::Warning, "license", "missing `license`")),
    }

    match map.get("triggers") {
        None | Some(Value::Null) => {
            warnings.push(issue(Severity::Warning, "triggers", "missing `triggers`"));
        }
        Some(value) => match lenient_list(value) {
            Some(list) if list.is_empty() => {
                warnings.push(issue(Severity::Warning, "triggers", "`triggers` is empty"));
            }
            Some(_) => {}
            None => warnings.push(issue(
                Severity::Warning,
                "triggers",
                "`triggers` must be a string or a list of strings",
            )),
        },
    }

    match map.get("allowed-tools") {
        None | Some(Value::Null) => warnings.push(issue(
            Severity::Warning,
            "allowed-tools",
            "missing `allowed-tools`",
        )),
        Some(value) => match lenient_list(value) {
            Some(list) if list.is_empty() => warnings.push(issue(
                Severity::Warning,
                "allowed-tools",
                "`allowed-tools` is empty",
            )),
            Some(_) => {}
            None => warnings.push(issue(
                Severity::Warning,
                "allowed-tools",
                "`allowed-tools` must be a string or a list of strings",
            )),
        },
    }

    let non_ws = body.chars().filter(|c| !c.is_whitespace()).count();
    if non_ws == 0 {
        warnings.push(issue(Severity::Warning, "body", "body is empty"));
    } else if non_ws < 20 {
        warnings.push(issue(
            Severity::Warning,
            "body",
            format!("body has fewer than 20 non-whitespace characters ({non_ws})"),
        ));
    }

    let conforms = errors.is_empty();
    errors.extend(warnings);
    LintReport {
        name: report_name,
        conforms,
        issues: errors,
    }
}

pub fn lint_dir(dir: &Path) -> Result<LintReport, FormatError> {
    let file = resolve_skill_file(dir)?;
    let content = std::fs::read_to_string(&file)?;
    let mut report = lint_str(&content);
    if report.name != INVALID_NAME {
        if let Some(dir_name) = dir_name(dir) {
            if dir_name != report.name {
                report.issues.push(issue(
                    Severity::Warning,
                    "name",
                    format!(
                        "name `{}` does not match directory name `{dir_name}`",
                        report.name
                    ),
                ));
            }
        }
    }
    Ok(report)
}

fn dir_name(dir: &Path) -> Option<String> {
    let name = if dir.is_dir() {
        dir.file_name()?
    } else {
        dir.parent()?.file_name()?
    };
    Some(name.to_string_lossy().to_string())
}
