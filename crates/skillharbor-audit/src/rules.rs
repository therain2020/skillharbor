//! Compiled audit rules loaded from JSON and the embedded default rule pack.

use std::sync::LazyLock;

use regex::Regex;
use serde::Deserialize;

use crate::{AuditError, Severity};

#[derive(Debug, Clone, Deserialize)]
pub struct Rule {
    pub id: String,
    pub severity: Severity,
    pub category: String,
    #[serde(rename = "regex")]
    pub r#regex: String,
    pub message: String,
    pub applies_to: String,
}

#[derive(Debug)]
pub(crate) struct CompiledRule {
    pub(crate) rule: Rule,
    pub(crate) regex: Regex,
}

#[derive(Debug)]
pub struct RuleSet {
    rules: Vec<CompiledRule>,
}

impl RuleSet {
    /// Parses a JSON array of [`Rule`] entries and compiles each regex.
    pub fn from_json(s: &str) -> Result<Self, AuditError> {
        let rules: Vec<Rule> = serde_json::from_str(s)
            .map_err(|e| AuditError::InvalidRules(format!("failed to parse rule JSON: {e}")))?;
        Self::from_rules(rules)
    }

    fn from_rules(rules: Vec<Rule>) -> Result<Self, AuditError> {
        let mut compiled = Vec::with_capacity(rules.len());
        for rule in rules {
            if !matches!(rule.applies_to.as_str(), "md" | "script" | "any") {
                return Err(AuditError::InvalidRules(format!(
                    "rule `{}` has invalid applies_to `{}`",
                    rule.id, rule.applies_to
                )));
            }
            let regex = Regex::new(&rule.r#regex).map_err(|e| {
                AuditError::InvalidRules(format!("rule `{}` regex failed: {e}", rule.id))
            })?;
            compiled.push(CompiledRule { rule, regex });
        }
        Ok(Self { rules: compiled })
    }

    /// Embedded default rule pack (`rules/default.json`).
    pub fn default_set() -> &'static RuleSet {
        static SET: LazyLock<RuleSet> = LazyLock::new(|| {
            RuleSet::from_json(include_str!("../rules/default.json"))
                .expect("embedded default rules must compile")
        });
        &SET
    }

    pub fn count(&self) -> usize {
        self.rules.len()
    }

    pub(crate) fn iter(&self) -> impl Iterator<Item = &CompiledRule> {
        self.rules.iter()
    }
}
