use std::path::Path;

use serde::{Deserialize, Serialize};

use crate::env::EnvironmentSpec;
use crate::error::{Result, SkillharborError};

pub const SKILL_FILE_NAME: &str = "SKILL.md";
pub const MAX_NAME_LEN: usize = 64;
pub const MAX_DESC_LEN: usize = 1024;

/// Declared permissions from `permissions:` frontmatter. Defaults are deny.
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq, Default)]
pub struct Permissions {
    #[serde(default)]
    pub network: bool,
    #[serde(default)]
    pub exec: Vec<String>,
    #[serde(default)]
    pub fs: Vec<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct SkillManifest {
    pub name: String,
    pub description: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub version: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub license: Option<String>,
    #[serde(default)]
    pub allowed_tools: Vec<String>,
    #[serde(default)]
    pub triggers: Vec<String>,
    #[serde(default)]
    pub permissions: Permissions,
    #[serde(default, skip_serializing_if = "EnvironmentSpec::is_empty")]
    pub environment: EnvironmentSpec,
    #[serde(skip)]
    pub body: String,
}

impl SkillManifest {
    pub fn parse_str(input: &str) -> Result<Self> {
        let (frontmatter, body) = split_frontmatter(input)?;
        let raw: serde_yaml_ng::Value = serde_yaml_ng::from_str(frontmatter)?;
        let value = serde_json::to_value(&raw)?;
        let obj = value.as_object().ok_or_else(|| {
            SkillharborError::Manifest("frontmatter must be a YAML mapping".into())
        })?;

        let name = match obj.get("name") {
            Some(serde_json::Value::String(s)) => s.trim().to_string(),
            Some(_) => return Err(SkillharborError::Manifest("`name` must be a string".into())),
            None => return Err(SkillharborError::Manifest("missing `name`".into())),
        };
        validate_name(&name)?;

        let description = match obj.get("description") {
            Some(serde_json::Value::String(s)) => s.trim().to_string(),
            Some(_) => {
                return Err(SkillharborError::Manifest(
                    "`description` must be a string".into(),
                ))
            }
            None => return Err(SkillharborError::Manifest("missing `description`".into())),
        };
        if description.is_empty() {
            return Err(SkillharborError::Manifest(
                "`description` must not be empty".into(),
            ));
        }
        if description.chars().count() > MAX_DESC_LEN {
            return Err(SkillharborError::Manifest(format!(
                "`description` exceeds {MAX_DESC_LEN} characters"
            )));
        }

        let version = opt_string(obj, "version")?;
        let license = opt_string(obj, "license")?;
        let allowed_tools = string_list(obj, "allowed-tools")?;
        let triggers = string_list(obj, "triggers")?;
        let permissions = parse_permissions(obj.get("permissions"))?;
        let environment = parse_environment(obj)?;

        Ok(Self {
            name,
            description,
            version,
            license,
            allowed_tools,
            triggers,
            permissions,
            environment,
            body: body.to_string(),
        })
    }

    /// Parses `<dir>/SKILL.md`. `dir` may also point directly at a SKILL.md file.
    pub fn from_path(path: &Path) -> Result<Self> {
        let file = if path.is_dir() {
            path.join(SKILL_FILE_NAME)
        } else {
            path.to_path_buf()
        };
        let content = std::fs::read_to_string(&file)?;
        Self::parse_str(&content)
    }

    /// Short one-line metadata preview used for retrieval results.
    pub fn preview(&self) -> String {
        let d = self.description.replace(['\n', '\r'], " ");
        if d.chars().count() > 240 {
            let mut s: String = d.chars().take(237).collect();
            s.push_str("...");
            s
        } else {
            d
        }
    }
}

fn split_frontmatter(input: &str) -> Result<(&str, &str)> {
    let text = input.strip_prefix('\u{feff}').unwrap_or(input);
    let mut lines = text.split_inclusive('\n');
    let first = lines
        .next()
        .ok_or_else(|| SkillharborError::Manifest("empty file".into()))?;
    if first.trim_end_matches(['\r', '\n']).trim() != "---" {
        return Err(SkillharborError::Manifest(
            "missing YAML frontmatter (file must start with `---`)".into(),
        ));
    }
    let mut consumed = first.len();
    let mut fm_end: Option<(usize, usize)> = None;
    for line in lines {
        let trimmed = line.trim_end_matches(['\r', '\n']);
        let line_start = consumed;
        consumed += line.len();
        if trimmed.trim() == "---" {
            fm_end = Some((line_start, consumed));
            break;
        }
    }
    let (fm_end_start, body_start) =
        fm_end.ok_or_else(|| SkillharborError::Manifest("unterminated YAML frontmatter".into()))?;
    let frontmatter = &text[first.len()..fm_end_start];
    let body = &text[body_start..];
    Ok((frontmatter, body))
}

fn validate_name(name: &str) -> Result<()> {
    if name.is_empty() || name.len() > MAX_NAME_LEN {
        return Err(SkillharborError::Manifest(format!(
            "`name` must be 1..={MAX_NAME_LEN} characters"
        )));
    }
    if name.starts_with('-') || name.ends_with('-') || name.contains("--") {
        return Err(SkillharborError::Manifest(format!(
            "`name` must be kebab-case without leading/trailing/double hyphens: {name}"
        )));
    }
    if !name
        .chars()
        .all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || c == '-')
    {
        return Err(SkillharborError::Manifest(format!(
            "`name` must contain only lowercase letters, digits and hyphens: {name}"
        )));
    }
    Ok(())
}

fn opt_string(
    obj: &serde_json::Map<String, serde_json::Value>,
    key: &str,
) -> Result<Option<String>> {
    match obj.get(key) {
        None | Some(serde_json::Value::Null) => Ok(None),
        Some(serde_json::Value::String(s)) => Ok(Some(s.trim().to_string())),
        Some(_) => Err(SkillharborError::Manifest(format!(
            "`{key}` must be a string"
        ))),
    }
}

fn string_list(obj: &serde_json::Map<String, serde_json::Value>, key: &str) -> Result<Vec<String>> {
    match obj.get(key) {
        None | Some(serde_json::Value::Null) => Ok(Vec::new()),
        Some(serde_json::Value::String(s)) => Ok(s
            .split(|c: char| c == ',' || c.is_whitespace())
            .filter(|t| !t.is_empty())
            .map(ToString::to_string)
            .collect()),
        Some(serde_json::Value::Array(items)) => {
            let mut out = Vec::with_capacity(items.len());
            for item in items {
                match item {
                    serde_json::Value::String(s) => out.push(s.clone()),
                    _ => {
                        return Err(SkillharborError::Manifest(format!(
                            "`{key}` must be a list of strings"
                        )))
                    }
                }
            }
            Ok(out)
        }
        Some(_) => Err(SkillharborError::Manifest(format!(
            "`{key}` must be a string or a list of strings"
        ))),
    }
}

fn parse_permissions(value: Option<&serde_json::Value>) -> Result<Permissions> {
    let Some(value) = value else {
        return Ok(Permissions::default());
    };
    if value.is_null() {
        return Ok(Permissions::default());
    }
    let obj = value
        .as_object()
        .ok_or_else(|| SkillharborError::Manifest("`permissions` must be a mapping".into()))?;
    let network = match obj.get("network") {
        None | Some(serde_json::Value::Null) => false,
        Some(serde_json::Value::Bool(b)) => *b,
        Some(_) => {
            return Err(SkillharborError::Manifest(
                "`permissions.network` must be a boolean".into(),
            ))
        }
    };
    Ok(Permissions {
        network,
        exec: serde_json::from_value(
            obj.get("exec")
                .cloned()
                .unwrap_or(serde_json::Value::Array(vec![])),
        )
        .map_err(|_| {
            SkillharborError::Manifest("`permissions.exec` must be a list of strings".into())
        })?,
        fs: serde_json::from_value(
            obj.get("fs")
                .cloned()
                .unwrap_or(serde_json::Value::Array(vec![])),
        )
        .map_err(|_| {
            SkillharborError::Manifest("`permissions.fs` must be a list of strings".into())
        })?,
    })
}

fn parse_environment(
    obj: &serde_json::Map<String, serde_json::Value>,
) -> Result<EnvironmentSpec> {
    let env_obj = obj.get("environment").and_then(|v| v.as_object());
    let runtime = opt_string(obj, "runtime")?
        .or_else(|| env_obj.and_then(|m| opt_string(m, "runtime").ok().flatten()));
    let network = opt_string(obj, "network")?
        .or_else(|| env_obj.and_then(|m| opt_string(m, "network").ok().flatten()));
    let mut os = string_list(obj, "os")?;
    if os.is_empty() {
        if let Some(m) = env_obj {
            os = string_list(m, "os")?;
        }
    }
    Ok(EnvironmentSpec {
        runtime,
        network,
        os,
    })
}
