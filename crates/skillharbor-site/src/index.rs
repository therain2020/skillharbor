//! Static BM25 search index built from the catalog manifest.

use std::collections::{BTreeMap, BTreeSet};
use std::path::Path;

use serde::{Deserialize, Serialize};
use skillharbor_catalog::catalog::{
    infer_tier, load_manifest, tier_badge, CatalogEntry, INDEX_DIR,
};
use skillharbor_core::env::EnvironmentSpec;
use skillharbor_core::now_unix;

use crate::tokenize::tokenize;
use crate::{write_json_file, SiteError};

pub const STATIC_INDEX_VERSION: u32 = 1;
pub const BM25_K1: f64 = 1.2;
pub const BM25_B: f64 = 0.75;
pub const SEARCH_INDEX_FILE: &str = "search-index.json";
pub const STATS_FILE: &str = "stats.json";
const SCORE_TIE_EPSILON: f64 = 1e-9;

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct StaticDoc {
    pub id: usize,
    pub name: String,
    pub description: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub version: Option<String>,
    #[serde(default)]
    pub triggers: Vec<String>,
    #[serde(default)]
    pub scenarios: Vec<String>,
    pub source: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub source_repo: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub source_commit: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub team: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub tier: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub badge: Option<String>,
    pub visibility: String,
    #[serde(default, skip_serializing_if = "EnvironmentSpec::is_empty")]
    pub environment: EnvironmentSpec,
    pub content_hash: String,
    pub path: String,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct StaticIndex {
    pub version: u32,
    pub generated_at: u64,
    pub docs: Vec<StaticDoc>,
    pub doc_len: Vec<u32>,
    pub avg_dl: f64,
    pub k1: f64,
    pub b: f64,
    pub terms: BTreeMap<String, Vec<(usize, u32)>>,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct StaticHit {
    pub doc_id: usize,
    pub name: String,
    pub description: String,
    pub score: f64,
    pub source: String,
    pub scenarios: Vec<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub tier: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub badge: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct StaticStats {
    pub generated_at: u64,
    pub skills: usize,
    pub sources: usize,
    pub restricted_excluded: u32,
    pub deprecated_excluded: u32,
    pub terms: usize,
}

pub(crate) fn is_indexed(entry: &CatalogEntry) -> bool {
    !entry.deprecated
        && !entry.revoked
        && !entry.visibility.trim().eq_ignore_ascii_case("restricted")
}

fn document_text(entry: &CatalogEntry) -> String {
    format!(
        "{} {} {} {}",
        entry.name,
        entry.description,
        entry.triggers.join(" "),
        entry.scenarios.join(" ")
    )
}

pub(crate) fn build_index_from_entries(
    entries: &[&CatalogEntry],
    generated_at: u64,
) -> StaticIndex {
    let mut docs = Vec::with_capacity(entries.len());
    let mut doc_len = Vec::with_capacity(entries.len());
    let mut terms: BTreeMap<String, Vec<(usize, u32)>> = BTreeMap::new();
    let mut total_len: u64 = 0;

    for (id, entry) in entries.iter().enumerate() {
        let tokens = tokenize(&document_text(entry));
        doc_len.push(tokens.len() as u32);
        total_len += tokens.len() as u64;
        let mut tf: BTreeMap<String, u32> = BTreeMap::new();
        for token in tokens {
            *tf.entry(token).or_insert(0) += 1;
        }
        for (token, count) in tf {
            terms.entry(token).or_default().push((id, count));
        }
        let tier = infer_tier(&entry.source, entry.team.as_deref(), entry.tier.as_deref());
        let badge = tier_badge(&tier).to_string();
        docs.push(StaticDoc {
            id,
            name: entry.name.clone(),
            description: entry.description.clone(),
            version: entry.version.clone(),
            triggers: entry.triggers.clone(),
            scenarios: entry.scenarios.clone(),
            source: entry.source.clone(),
            source_repo: entry.source_repo.clone(),
            source_commit: entry.source_commit.clone(),
            team: entry.team.clone(),
            tier: Some(tier),
            badge: Some(badge),
            visibility: entry.visibility.clone(),
            environment: entry.environment.clone(),
            content_hash: entry.content_hash.clone(),
            path: format!("skills/{}/", entry.name),
        });
    }

    let avg_dl = if docs.is_empty() {
        0.0
    } else {
        total_len as f64 / docs.len() as f64
    };

    StaticIndex {
        version: STATIC_INDEX_VERSION,
        generated_at,
        docs,
        doc_len,
        avg_dl,
        k1: BM25_K1,
        b: BM25_B,
        terms,
    }
}

/// Build from repo_root/catalog/_index/manifest.json.
pub fn build_static_index(repo_root: &Path) -> Result<StaticIndex, SiteError> {
    let manifest = load_manifest(repo_root).map_err(|e| SiteError::Catalog(e.to_string()))?;
    let entries: Vec<&CatalogEntry> = manifest.entries.iter().filter(|e| is_indexed(e)).collect();
    Ok(build_index_from_entries(&entries, now_unix()))
}

fn is_variant_doc(doc: &StaticDoc) -> bool {
    doc.name.contains("--")
}

fn tier_rank(doc: &StaticDoc) -> u8 {
    let resolved = doc
        .tier
        .as_deref()
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(|s| s.to_ascii_lowercase())
        .unwrap_or_else(|| infer_tier(&doc.source, doc.team.as_deref(), None));
    match resolved.as_str() {
        "corp" | "company" | "enterprise" | "org" => 0,
        "dept" | "department" | "bu" | "division" => 1,
        "team" => 2,
        "local" | "adopted" => 3,
        _ => 4,
    }
}

/// BM25 search over the static index; empty query or no hits -> empty vec.
pub fn search_static(index: &StaticIndex, query: &str, k: usize) -> Vec<StaticHit> {
    if k == 0 || index.docs.is_empty() {
        return Vec::new();
    }
    let unique: BTreeSet<String> = tokenize(query).into_iter().collect();
    if unique.is_empty() {
        return Vec::new();
    }

    let n = index.docs.len() as f64;
    let mut scores: BTreeMap<usize, f64> = BTreeMap::new();
    for token in &unique {
        let Some(postings) = index.terms.get(token) else {
            continue;
        };
        let df = postings.len() as f64;
        let idf = (1.0 + (n - df + 0.5) / (df + 0.5)).ln();
        for &(doc_id, tf) in postings {
            if doc_id >= index.docs.len() || doc_id >= index.doc_len.len() {
                continue;
            }
            let dl = index.doc_len[doc_id] as f64;
            let ratio = if index.avg_dl > 0.0 {
                dl / index.avg_dl
            } else {
                0.0
            };
            let tf = tf as f64;
            let denom = tf + index.k1 * (1.0 - index.b + index.b * ratio);
            if denom <= 0.0 {
                continue;
            }
            *scores.entry(doc_id).or_insert(0.0) += idf * tf * (index.k1 + 1.0) / denom;
        }
    }

    let mut ranked: Vec<(usize, f64)> = scores.into_iter().filter(|(_, s)| *s > 0.0).collect();
    ranked.sort_by(|a, b| b.1.total_cmp(&a.1).then_with(|| a.0.cmp(&b.0)));

    let mut start = 0;
    while start < ranked.len() {
        let base_score = ranked[start].1;
        let mut end = start + 1;
        while end < ranked.len() && (base_score - ranked[end].1).abs() < SCORE_TIE_EPSILON {
            end += 1;
        }
        if end - start > 1 {
            ranked[start..end].sort_by(|a, b| {
                let da = &index.docs[a.0];
                let db = &index.docs[b.0];
                is_variant_doc(da)
                    .cmp(&is_variant_doc(db))
                    .then_with(|| tier_rank(da).cmp(&tier_rank(db)))
                    .then_with(|| da.name.cmp(&db.name))
                    .then_with(|| a.0.cmp(&b.0))
            });
        }
        start = end;
    }
    ranked.truncate(k);

    ranked
        .into_iter()
        .map(|(doc_id, score)| {
            let doc = &index.docs[doc_id];
            StaticHit {
                doc_id,
                name: doc.name.clone(),
                description: doc.description.clone(),
                score,
                source: doc.source.clone(),
                scenarios: doc.scenarios.clone(),
                tier: doc.tier.clone(),
                badge: doc.badge.clone(),
            }
        })
        .collect()
}

/// Write catalog/_index/search-index.json and catalog/_index/stats.json.
pub fn write_static_artifacts(repo_root: &Path) -> Result<Vec<String>, SiteError> {
    let manifest = load_manifest(repo_root).map_err(|e| SiteError::Catalog(e.to_string()))?;
    let entries: Vec<&CatalogEntry> = manifest.entries.iter().filter(|e| is_indexed(e)).collect();
    let generated_at = now_unix();
    let index = build_index_from_entries(&entries, generated_at);
    let stats = StaticStats {
        generated_at,
        skills: index.docs.len(),
        sources: index
            .docs
            .iter()
            .map(|d| d.source.as_str())
            .collect::<BTreeSet<_>>()
            .len(),
        restricted_excluded: manifest
            .entries
            .iter()
            .filter(|e| e.visibility.trim().eq_ignore_ascii_case("restricted"))
            .count() as u32,
        deprecated_excluded: manifest.entries.iter().filter(|e| e.deprecated).count() as u32,
        terms: index.terms.len(),
    };

    let dir = repo_root.join(INDEX_DIR);
    let index_path = dir.join(SEARCH_INDEX_FILE);
    let stats_path = dir.join(STATS_FILE);
    write_json_file(&index_path, &index)?;
    write_json_file(&stats_path, &stats)?;
    Ok(vec![
        index_path.to_string_lossy().to_string(),
        stats_path.to_string_lossy().to_string(),
    ])
}

#[cfg(test)]
mod tests {
    use super::*;
    use skillharbor_catalog::catalog::{save_revoked, RevokedEntry, RevokedFile};
    use skillharbor_catalog::{apply_sync, plan_sync, SourceConfig, SourceEntry, SyncOptions};

    fn write_skill(root: &Path, name: &str, desc: &str, marker: &str) {
        let dir = root.join(name);
        std::fs::create_dir_all(&dir).unwrap();
        let content = format!(
            "---\nname: {name}\ndescription: {desc}\nversion: 1.0.0\nlicense: MIT\ntriggers:\n  - {name}\n---\n# {name}\n\n{marker}\n"
        );
        std::fs::write(dir.join("SKILL.md"), content).unwrap();
    }

    fn make_source(name: &str, root: &Path, tier: &str, visibility: &str) -> SourceEntry {
        SourceEntry {
            name: name.to_string(),
            kind: "dir".to_string(),
            location: root.to_string_lossy().to_string(),
            subpath: None,
            branch: "main".to_string(),
            visibility: visibility.to_string(),
            team: Some(name.to_string()),
            tier: Some(tier.to_string()),
            on_change: "commit".to_string(),
        }
    }

    #[test]
    fn multitier_variants_indexed_and_restricted_or_revoked_excluded() {
        let repo = tempfile::tempdir().unwrap();
        let corp_src = tempfile::tempdir().unwrap();
        let dept_src = tempfile::tempdir().unwrap();
        let team_src = tempfile::tempdir().unwrap();
        let secret_src = tempfile::tempdir().unwrap();

        write_skill(
            corp_src.path(),
            "weekly-report",
            "Generate weekly status report",
            "CORP WEEKLY BODY",
        );
        write_skill(
            dept_src.path(),
            "weekly-report",
            "Generate weekly status report for ops",
            "DEPT WEEKLY BODY",
        );
        write_skill(
            team_src.path(),
            "weekly-report",
            "Generate weekly status report for alpha",
            "TEAM WEEKLY BODY",
        );
        write_skill(
            secret_src.path(),
            "weekly-report",
            "Secret weekly status report",
            "TOP SECRET VARIANT MARKER",
        );

        let cfg = SourceConfig {
            sources: vec![
                make_source("corp-base", corp_src.path(), "corp", "org"),
                make_source("dept-ops", dept_src.path(), "dept", "org"),
                make_source("team-alpha", team_src.path(), "team", "org"),
                make_source("secret-sec", secret_src.path(), "dept", "restricted"),
            ],
        };
        let opts = SyncOptions::new(repo.path().to_path_buf());
        let plan = plan_sync(&cfg, &opts).unwrap();
        apply_sync(&cfg, &plan, &opts).unwrap();

        write_static_artifacts(repo.path()).unwrap();
        let index_json =
            std::fs::read_to_string(repo.path().join(INDEX_DIR).join(SEARCH_INDEX_FILE)).unwrap();
        assert!(!index_json.contains("TOP SECRET VARIANT MARKER"));
        assert!(!index_json.contains("weekly-report--secret-sec"));

        let index: StaticIndex = serde_json::from_str(&index_json).unwrap();
        let find_doc = |name: &str| index.docs.iter().find(|d| d.name == name).unwrap();
        assert_eq!(
            find_doc("weekly-report").badge.as_deref(),
            Some("[Corp-Audited]")
        );
        assert_eq!(
            find_doc("weekly-report--dept-ops").badge.as_deref(),
            Some("[Dept-Audited]")
        );
        assert_eq!(
            find_doc("weekly-report--team-alpha").badge.as_deref(),
            Some("[Team-Local]")
        );
        assert_eq!(index.docs.len(), 3);

        let stats: StaticStats = serde_json::from_str(
            &std::fs::read_to_string(repo.path().join(INDEX_DIR).join(STATS_FILE)).unwrap(),
        )
        .unwrap();
        assert_eq!(stats.skills, 3);
        assert_eq!(stats.restricted_excluded, 1);

        let hits = search_static(&index, "weekly report", 10);
        assert_eq!(hits.len(), 3);
        assert!(hits.iter().any(|h| h.name == "weekly-report"));
        assert!(hits.iter().any(|h| h.name == "weekly-report--dept-ops"));
        assert!(hits.iter().any(|h| h.name == "weekly-report--team-alpha"));

        save_revoked(
            repo.path(),
            &RevokedFile {
                revoked: vec![RevokedEntry {
                    name: "weekly-report--team-alpha".to_string(),
                    reason: Some("team flaw".to_string()),
                    revoked_at: 1,
                    source: None,
                }],
            },
        )
        .unwrap();
        let plan2 = plan_sync(&cfg, &opts).unwrap();
        apply_sync(&cfg, &plan2, &opts).unwrap();

        let after = build_static_index(repo.path()).unwrap();
        assert_eq!(after.docs.len(), 2);
        assert!(after
            .docs
            .iter()
            .all(|d| d.name != "weekly-report--team-alpha"));
    }

    #[test]
    fn search_static_tie_breaks_by_primary_then_tier() {
        let mk_entry = |name: &str, source: &str, tier: &str, path: &str| {
            serde_json::from_value::<CatalogEntry>(serde_json::json!({
                "name": name,
                "description": "Shared weekly report helper",
                "version": "1.0.0",
                "license": "MIT",
                "triggers": ["weekly"],
                "scenarios": ["docs"],
                "source": source,
                "content_hash": format!("sha256:{name}"),
                "tier": tier,
                "visibility": "org",
                "path": path,
                "synced_at": 1u64,
                "deprecated": false,
                "revoked": false,
            }))
            .unwrap()
        };

        let entries = [
            mk_entry(
                "alpha--local",
                "local-src",
                "local",
                "catalog/_variants/local-src--alpha",
            ),
            mk_entry(
                "alpha--team",
                "team-src",
                "team",
                "catalog/_variants/team-src--alpha",
            ),
            mk_entry("alpha", "team-main", "team", "catalog/alpha"),
            mk_entry(
                "alpha--dept",
                "dept-src",
                "dept",
                "catalog/_variants/dept-src--alpha",
            ),
            mk_entry("alpha", "dept-main", "dept", "catalog/alpha"),
            mk_entry(
                "alpha--corp",
                "corp-src",
                "corp",
                "catalog/_variants/corp-src--alpha",
            ),
            mk_entry("alpha", "corp-main", "corp", "catalog/alpha"),
        ];
        let refs: Vec<&CatalogEntry> = entries.iter().collect();
        let index = build_index_from_entries(&refs, 1);

        // Query a token that matches every doc identically; override doc_len to guarantee equal BM25 scores.
        let mut uniform = index.clone();
        uniform.doc_len.fill(10);
        uniform.avg_dl = 10.0;

        let hits = search_static(&uniform, "weekly", 10);
        assert_eq!(hits.len(), 7);
        let order: Vec<(&str, &str)> = hits
            .iter()
            .map(|h| (h.tier.as_deref().unwrap_or(""), h.name.as_str()))
            .collect();
        // Primary skills ALWAYS beat variants on equal score (e.g. team primary beats corp variant),
        // then rank by tier: corp (0) < dept (1) < team (2) < local (3) < other (4).
        assert_eq!(
            order,
            vec![
                ("corp", "alpha"),
                ("dept", "alpha"),
                ("team", "alpha"),
                ("corp", "alpha--corp"),
                ("dept", "alpha--dept"),
                ("team", "alpha--team"),
                ("local", "alpha--local"),
            ]
        );
    }
}
