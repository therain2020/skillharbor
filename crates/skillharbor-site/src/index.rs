//! Static BM25 search index built from the catalog manifest.

use std::collections::{BTreeMap, BTreeSet};
use std::path::Path;

use serde::{Deserialize, Serialize};
use skillharbor_catalog::catalog::{infer_tier, load_manifest, tier_badge, CatalogEntry, INDEX_DIR};
use skillharbor_core::env::EnvironmentSpec;
use skillharbor_core::now_unix;

use crate::tokenize::tokenize;
use crate::{write_json_file, SiteError};

pub const STATIC_INDEX_VERSION: u32 = 1;
pub const BM25_K1: f64 = 1.2;
pub const BM25_B: f64 = 0.75;
pub const SEARCH_INDEX_FILE: &str = "search-index.json";
pub const STATS_FILE: &str = "stats.json";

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
    ranked.sort_by(|a, b| {
        b.1.partial_cmp(&a.1)
            .unwrap_or(std::cmp::Ordering::Equal)
            .then_with(|| a.0.cmp(&b.0))
    });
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
