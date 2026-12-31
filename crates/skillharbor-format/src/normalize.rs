use std::path::Path;

use serde_yaml_ng::{Mapping, Value};
use skillharbor_core::manifest::{Permissions, MAX_DESC_LEN, MAX_NAME_LEN};

use crate::meta::{ensure_meta, read_meta};
use crate::yaml::{
    emit_list, emit_permissions, parse_mapping, quote, split_frontmatter, split_list_string,
};
use crate::{resolve_skill_file, skill_dir_of, CanonicalSkill, FormatError, NormalizeResult};

const NAME_KEYS: &[&str] = &["name", "title", "skill"];
const DESCRIPTION_KEYS: &[&str] = &["description", "desc", "summary"];
const ALLOWED_TOOLS_ALIASES: &[&str] = &["allowed_tools", "allowedTools", "tools", "allowed"];
const TRIGGER_ALIASES: &[&str] = &["tags"];
const SCENARIO_ALIASES: &[&str] = &["scene", "category"];

pub(crate) struct Parsed {
    pub(crate) skill: CanonicalSkill,
    pub(crate) has_permissions: bool,
    pub(crate) changes: Vec<String>,
}

fn normalize_name(raw: &str) -> String {
    let mut out = String::new();
    for c in raw.trim().chars() {
        let lower = c.to_ascii_lowercase();
        if lower.is_ascii_lowercase() || lower.is_ascii_digit() {
            out.push(lower);
        } else if !out.is_empty() && !out.ends_with('-') {
            out.push('-');
        }
    }
    while out.ends_with('-') {
        out.pop();
    }
    if out.chars().count() > MAX_NAME_LEN {
        out = out.chars().take(MAX_NAME_LEN).collect();
        while out.ends_with('-') {
            out.pop();
        }
    }
    if out.is_empty() {
        out.push_str("skill");
    }
    out
}

fn truncate_description(description: &str) -> String {
    if description.chars().count() <= MAX_DESC_LEN {
        return description.to_string();
    }
    let mut out: String = description.chars().take(MAX_DESC_LEN - 3).collect();
    out.push_str("...");
    out
}

fn is_empty_value(value: &Value) -> bool {
    match value {
        Value::Null => true,
        Value::String(s) => s.trim().is_empty(),
        Value::Sequence(seq) => seq.is_empty(),
        Value::Mapping(map) => map.is_empty(),
        _ => false,
    }
}

fn list_from_sequence(seq: &[Value]) -> (Vec<String>, bool) {
    let mut items = Vec::with_capacity(seq.len());
    let mut normalized = false;
    for item in seq {
        match item {
            Value::String(s) => {
                let trimmed = s.trim();
                if trimmed.is_empty() {
                    normalized = true;
                    continue;
                }
                if trimmed != s {
                    normalized = true;
                }
                items.push(trimmed.to_string());
            }
            Value::Number(n) => {
                normalized = true;
                items.push(n.to_string());
            }
            Value::Bool(b) => {
                normalized = true;
                items.push(b.to_string());
            }
            _ => normalized = true,
        }
    }
    (items, normalized)
}

fn normalize_list_field(
    map: &Mapping,
    canonical: &str,
    aliases: &[&str],
    changes: &mut Vec<String>,
) -> Vec<String> {
    let mut found: Option<(&Value, &str)> = None;
    if let Some(value) = map.get(canonical) {
        if !is_empty_value(value) {
            found = Some((value, canonical));
        }
    }
    if found.is_none() {
        for &alias in aliases {
            if let Some(value) = map.get(alias) {
                if !is_empty_value(value) {
                    found = Some((value, alias));
                    break;
                }
            }
        }
    }
    let Some((value, key)) = found else {
        return Vec::new();
    };
    if key != canonical {
        changes.push(format!("{key} -> {canonical}"));
    }
    match value {
        Value::String(s) => {
            changes.push(format!("{canonical}: string -> list"));
            split_list_string(s)
        }
        Value::Sequence(seq) => {
            let (items, normalized) = list_from_sequence(seq);
            if normalized {
                changes.push(format!("{canonical} normalized"));
            }
            items
        }
        _ => {
            changes.push(format!("{canonical}: invalid value ignored"));
            Vec::new()
        }
    }
}

fn permission_list(
    perm_map: &Mapping,
    key: &str,
    changes: &mut Vec<String>,
    defaults_filled: &mut bool,
) -> Vec<String> {
    match perm_map.get(key) {
        None | Some(Value::Null) => {
            *defaults_filled = true;
            Vec::new()
        }
        Some(Value::String(s)) => {
            changes.push(format!("permissions.{key}: string -> list"));
            split_list_string(s)
        }
        Some(Value::Sequence(seq)) => {
            let (items, normalized) = list_from_sequence(seq);
            if normalized {
                changes.push(format!("permissions.{key} normalized"));
            }
            items
        }
        Some(_) => {
            changes.push(format!("permissions.{key}: invalid value ignored"));
            Vec::new()
        }
    }
}

fn find_string<'a>(map: &Mapping, keys: &[&'a str]) -> Option<(&'a str, String)> {
    keys.iter().find_map(|&key| match map.get(key) {
        Some(Value::String(s)) if !s.trim().is_empty() => Some((key, s.clone())),
        _ => None,
    })
}

pub(crate) fn parse_internal(markdown: &str) -> Result<Parsed, FormatError> {
    let input_lf = markdown.replace("\r\n", "\n");
    let had_bom = input_lf.starts_with('\u{feff}');
    let (frontmatter, body) =
        split_frontmatter(&input_lf).map_err(|m| FormatError::Manifest(m.to_string()))?;
    let map = parse_mapping(frontmatter)?;
    let mut changes = Vec::new();
    if had_bom {
        changes.push("removed UTF-8 BOM".to_string());
    }

    let name = match find_string(&map, NAME_KEYS) {
        Some((key, raw)) => {
            if key != "name" {
                changes.push(format!("{key} -> name"));
            }
            let normalized = normalize_name(&raw);
            if normalized != raw {
                changes.push(format!("name normalized: {raw:?} -> {normalized:?}"));
            }
            normalized
        }
        None => {
            changes.push("name defaulted to \"skill\"".to_string());
            "skill".to_string()
        }
    };

    let description = match find_string(&map, DESCRIPTION_KEYS) {
        Some((key, raw)) => {
            if key != "description" {
                changes.push(format!("{key} -> description"));
            }
            let collapsed = raw.split_whitespace().collect::<Vec<_>>().join(" ");
            if collapsed != raw {
                changes.push("description whitespace collapsed".to_string());
            }
            let truncated = truncate_description(&collapsed);
            if truncated != collapsed {
                changes.push(format!(
                    "description truncated to {MAX_DESC_LEN} characters"
                ));
            }
            truncated
        }
        None => {
            changes.push("description missing".to_string());
            String::new()
        }
    };

    let version = match map.get("version") {
        Some(Value::String(s)) if !s.trim().is_empty() => {
            let trimmed = s.trim();
            if trimmed != s {
                changes.push("version trimmed".to_string());
            }
            trimmed.to_string()
        }
        Some(Value::Number(n)) => {
            let version = n.to_string();
            changes.push(format!(
                "version converted from number to string: {version}"
            ));
            version
        }
        _ => {
            changes.push("version defaulted to \"0.1.0\"".to_string());
            "0.1.0".to_string()
        }
    };

    let license = match map.get("license") {
        Some(Value::String(s)) if !s.trim().is_empty() => Some(s.trim().to_string()),
        _ => None,
    };

    let triggers = normalize_list_field(&map, "triggers", TRIGGER_ALIASES, &mut changes);
    let allowed_tools =
        normalize_list_field(&map, "allowed-tools", ALLOWED_TOOLS_ALIASES, &mut changes);
    let scenarios = normalize_list_field(&map, "scenarios", SCENARIO_ALIASES, &mut changes);

    let mut permissions = Permissions::default();
    let mut has_permissions = false;
    if let Some(Value::Mapping(perm_map)) = map.get("permissions") {
        if ["network", "exec", "fs"]
            .iter()
            .any(|&key| perm_map.get(key).is_some())
        {
            has_permissions = true;
            let mut defaults_filled = false;
            match perm_map.get("network") {
                None | Some(Value::Null) => defaults_filled = true,
                Some(Value::Bool(b)) => permissions.network = *b,
                Some(Value::String(s)) => {
                    permissions.network = s.trim().eq_ignore_ascii_case("true");
                    changes.push("permissions.network coerced to boolean".to_string());
                }
                Some(_) => {
                    changes.push("permissions.network coerced to boolean".to_string());
                }
            }
            permissions.exec =
                permission_list(perm_map, "exec", &mut changes, &mut defaults_filled);
            permissions.fs = permission_list(perm_map, "fs", &mut changes, &mut defaults_filled);
            if defaults_filled {
                changes.push("permissions: defaults filled".to_string());
            }
        }
    }

    let env_map = match map.get("environment") {
        Some(Value::Mapping(m)) => Some(m),
        _ => None,
    };
    let runtime = find_string(&map, &["runtime"])
        .map(|(_, s)| s.trim().to_string())
        .or_else(|| {
            env_map.and_then(|m| find_string(m, &["runtime"]).map(|(_, s)| s.trim().to_string()))
        });
    let network = find_string(&map, &["network"])
        .map(|(_, s)| s.trim().to_string())
        .or_else(|| {
            env_map.and_then(|m| find_string(m, &["network"]).map(|(_, s)| s.trim().to_string()))
        });
    let mut os = normalize_list_field(&map, "os", &[], &mut changes);
    if os.is_empty() {
        if let Some(m) = env_map {
            os = normalize_list_field(m, "os", &[], &mut changes);
        }
    }
    let environment = skillharbor_core::env::EnvironmentSpec {
        runtime,
        network,
        os,
    };

    let skill = CanonicalSkill {
        name,
        description,
        version,
        license,
        triggers,
        allowed_tools,
        scenarios,
        permissions,
        environment,
        body: body.to_string(),
    };
    Ok(Parsed {
        skill,
        has_permissions,
        changes,
    })
}

pub fn parse_canonical(markdown: &str) -> Result<CanonicalSkill, FormatError> {
    Ok(parse_internal(markdown)?.skill)
}

pub fn normalize_str(markdown: &str) -> Result<NormalizeResult, FormatError> {
    let input_lf = markdown.replace("\r\n", "\n");
    let Parsed {
        skill,
        has_permissions,
        mut changes,
    } = parse_internal(&input_lf)?;

    let mut frontmatter = String::new();
    frontmatter.push_str(&format!("name: {}\n", quote(&skill.name)));
    frontmatter.push_str(&format!("description: {}\n", quote(&skill.description)));
    frontmatter.push_str(&format!("version: {}\n", quote(&skill.version)));
    if let Some(license) = &skill.license {
        frontmatter.push_str(&format!("license: {}\n", quote(license)));
    }
    if let Some(runtime) = &skill.environment.runtime {
        frontmatter.push_str(&format!("runtime: {}\n", quote(runtime)));
    }
    if let Some(network) = &skill.environment.network {
        frontmatter.push_str(&format!("network: {}\n", quote(network)));
    }
    if !skill.environment.os.is_empty() {
        emit_list(&mut frontmatter, "os", "", &skill.environment.os);
    }
    emit_list(&mut frontmatter, "triggers", "", &skill.triggers);
    emit_list(&mut frontmatter, "allowed-tools", "", &skill.allowed_tools);
    if !skill.scenarios.is_empty() {
        emit_list(&mut frontmatter, "scenarios", "", &skill.scenarios);
    }
    if has_permissions {
        emit_permissions(&mut frontmatter, &skill.permissions);
    }

    let mut output = format!("---\n{frontmatter}---\n{}", skill.body);
    if !output.ends_with('\n') {
        output.push('\n');
    }
    let changed = output != input_lf;
    if !changed {
        changes.clear();
    } else if changes.is_empty() {
        changes.push("canonical formatting applied".to_string());
    }
    Ok(NormalizeResult {
        markdown: output,
        changed,
        changes,
    })
}

pub fn normalize_dir(dir: &Path) -> Result<NormalizeResult, FormatError> {
    let file = resolve_skill_file(dir)?;
    let base = skill_dir_of(dir);
    let original = std::fs::read_to_string(&file)?;
    let mut result = normalize_str(&original)?;
    if result.changed {
        std::fs::write(&file, &result.markdown)?;
    }

    let existing = read_meta(&base)?;
    let meta = ensure_meta(&base)?;
    let mut changed = result.changed;
    match &existing {
        None => {
            result.changes.push("meta.json created".to_string());
            changed = true;
        }
        Some(old) if old != &meta => {
            result.changes.push("meta.json updated".to_string());
            changed = true;
        }
        Some(_) => {}
    }
    result.changed = changed;
    Ok(result)
}
