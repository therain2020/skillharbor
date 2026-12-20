//! Static compliance scanner for Agent Skills: rules, verdicts, evidence, quarantine.

pub mod llm;
pub mod permissions;
pub mod rules;
pub mod scan;

use serde::{Deserialize, Serialize};
use thiserror::Error;

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "lowercase")]
pub enum Severity {
    Critical,
    High,
    Medium,
    Low,
}

impl Severity {
    pub fn as_str(&self) -> &'static str {
        match self {
            Self::Critical => "critical",
            Self::High => "high",
            Self::Medium => "medium",
            Self::Low => "low",
        }
    }

    pub fn weight(&self) -> u32 {
        match self {
            Self::Critical => 100,
            Self::High => 40,
            Self::Medium => 15,
            Self::Low => 5,
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq, Default)]
#[serde(rename_all = "lowercase")]
pub enum Decision {
    Allow,
    #[default]
    Warn,
    Deny,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct Finding {
    pub rule_id: String,
    pub severity: Severity,
    pub category: String,
    pub file: String,
    pub line: usize,
    pub excerpt: String,
    pub message: String,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct Verdict {
    pub decision: Decision,
    pub score: u32,
    pub findings: Vec<Finding>,
    pub scanned_files: usize,
    pub content_hash: String,
}

#[derive(Debug, Error)]
pub enum AuditError {
    #[error("io error: {0}")]
    Io(#[from] std::io::Error),

    #[error("json error: {0}")]
    Json(#[from] serde_json::Error),

    #[error("manifest error: {0}")]
    Manifest(String),

    #[error("invalid rules: {0}")]
    InvalidRules(String),

    #[error("no SKILL.md found in {0}")]
    NoSkillFile(String),
}
