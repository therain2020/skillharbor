use std::path::Path;

use serde::{Deserialize, Serialize};

use crate::{read_optional_json, write_json, StoreError};

fn default_true() -> bool {
    true
}

fn default_auto_install() -> Vec<String> {
    vec!["verified".to_string(), "private".to_string()]
}

fn default_approval_sev() -> Vec<String> {
    vec!["high".to_string(), "medium".to_string()]
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct TrustConfig {
    #[serde(default)]
    pub verified_publishers: Vec<String>,
    #[serde(default = "default_auto_install")]
    pub auto_install: Vec<String>,
}

impl Default for TrustConfig {
    fn default() -> Self {
        Self {
            verified_publishers: Vec::new(),
            auto_install: default_auto_install(),
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct PolicyConfig {
    #[serde(default)]
    pub allowlist: Vec<String>,
    #[serde(default)]
    pub denylist: Vec<String>,
    #[serde(default)]
    pub trust: TrustConfig,
    #[serde(default = "default_true")]
    pub require_audit: bool,
    #[serde(default)]
    pub blocked_rules: Vec<String>,
    #[serde(default = "default_approval_sev")]
    pub approval_required: Vec<String>,
}

impl Default for PolicyConfig {
    fn default() -> Self {
        Self {
            allowlist: Vec::new(),
            denylist: Vec::new(),
            trust: TrustConfig::default(),
            require_audit: default_true(),
            blocked_rules: Vec::new(),
            approval_required: default_approval_sev(),
        }
    }
}

pub fn load_policy(path: &Path) -> Result<PolicyConfig, StoreError> {
    read_optional_json(path)
}

pub fn save_policy(path: &Path, p: &PolicyConfig) -> Result<(), StoreError> {
    write_json(path, p)
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
#[serde(tag = "decision", rename_all = "snake_case")]
pub enum PolicyDecision {
    Allow { reason: String },
    RequireApproval { reason: String },
    Deny { reason: String },
}

impl PolicyDecision {
    pub fn as_str(&self) -> &'static str {
        match self {
            Self::Allow { .. } => "allow",
            Self::RequireApproval { .. } => "require_approval",
            Self::Deny { .. } => "deny",
        }
    }

    pub fn reason(&self) -> &str {
        match self {
            Self::Allow { reason } | Self::RequireApproval { reason } | Self::Deny { reason } => {
                reason
            }
        }
    }
}

#[derive(Debug, Clone, Default)]
pub struct PolicyInput {
    pub skill: String,
    pub trust_tier: String,
    pub publisher: Option<String>,
    pub audit_decision: Option<String>,
    pub finding_severities: Vec<String>,
    pub rule_ids: Vec<String>,
    pub signed: bool,
}

pub fn evaluate(policy: &PolicyConfig, input: &PolicyInput) -> PolicyDecision {
    let tier = if input.trust_tier.is_empty() {
        "community"
    } else {
        input.trust_tier.as_str()
    };
    if policy.denylist.iter().any(|s| s == &input.skill) {
        return PolicyDecision::Deny {
            reason: "denylist".to_string(),
        };
    }
    if let Some(rule) = policy
        .blocked_rules
        .iter()
        .find(|r| input.rule_ids.iter().any(|id| id == *r))
    {
        return PolicyDecision::Deny {
            reason: format!("blocked rule {rule}"),
        };
    }
    if input.audit_decision.as_deref() == Some("deny") {
        return PolicyDecision::Deny {
            reason: "audit verdict: deny".to_string(),
        };
    }
    if !policy.allowlist.is_empty() && !policy.allowlist.contains(&input.skill) && tier != "private"
    {
        return PolicyDecision::RequireApproval {
            reason: "not in allowlist".to_string(),
        };
    }
    if policy.require_audit && input.audit_decision.is_none() {
        return PolicyDecision::RequireApproval {
            reason: "audit required".to_string(),
        };
    }
    if policy.trust.auto_install.iter().any(|t| t == tier)
        || policy.allowlist.contains(&input.skill)
    {
        return PolicyDecision::Allow {
            reason: format!("trusted tier: {tier}"),
        };
    }
    let severity = input
        .finding_severities
        .iter()
        .map(|s| s.to_lowercase())
        .find(|s| {
            policy
                .approval_required
                .iter()
                .any(|r| r.eq_ignore_ascii_case(s))
        });
    if input.audit_decision.as_deref() == Some("warn") || severity.is_some() {
        let severity = severity.unwrap_or_else(|| "warn".to_string());
        return PolicyDecision::RequireApproval {
            reason: format!("requires approval: {severity}"),
        };
    }
    PolicyDecision::RequireApproval {
        reason: format!("untrusted source: {tier}"),
    }
}

pub fn trust_tier_for(
    policy: &PolicyConfig,
    publisher: Option<&str>,
    explicit_tier: Option<&str>,
) -> String {
    if explicit_tier == Some("private") {
        return "private".to_string();
    }
    if let Some(p) = publisher {
        if policy.trust.verified_publishers.iter().any(|v| v == p) {
            return "verified".to_string();
        }
    }
    if explicit_tier == Some("verified") {
        return "verified".to_string();
    }
    "community".to_string()
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct Approval {
    pub skill: String,
    pub content_hash: String,
    pub approver: String,
    pub approved_at: u64,
}

#[derive(Debug, Clone, Serialize, Deserialize, Default, PartialEq)]
pub struct ApprovalStore {
    #[serde(default)]
    pub approvals: Vec<Approval>,
}

pub fn load_approvals(path: &Path) -> Result<ApprovalStore, StoreError> {
    read_optional_json(path)
}

pub fn save_approvals(path: &Path, s: &ApprovalStore) -> Result<(), StoreError> {
    write_json(path, s)
}

pub fn record_approval(
    path: &Path,
    skill: &str,
    content_hash: &str,
    approver: &str,
) -> Result<Approval, StoreError> {
    let mut store = load_approvals(path)?;
    let approval = Approval {
        skill: skill.to_string(),
        content_hash: content_hash.to_string(),
        approver: approver.to_string(),
        approved_at: skillharbor_core::now_unix(),
    };
    if let Some(existing) = store
        .approvals
        .iter_mut()
        .find(|a| a.skill == skill && a.content_hash == content_hash)
    {
        *existing = approval.clone();
    } else {
        store.approvals.push(approval.clone());
    }
    save_approvals(path, &store)?;
    Ok(approval)
}

pub fn is_approved(path: &Path, skill: &str, content_hash: &str) -> Result<bool, StoreError> {
    let store = load_approvals(path)?;
    Ok(store
        .approvals
        .iter()
        .any(|a| a.skill == skill && a.content_hash == content_hash))
}
