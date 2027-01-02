use std::collections::{BTreeMap, HashSet};
use std::path::{Path, PathBuf};
use std::time::Instant;

use serde::{Deserialize, Serialize};
use skillharbor_core::hash::hash_directory;
use skillharbor_core::manifest::{SkillManifest, SKILL_FILE_NAME};
use tantivy::collector::TopDocs;
use tantivy::query::AllQuery;
use tantivy::schema::{Field, Schema, Value as _, STORED, STRING, TEXT};
use tantivy::{Index, TantivyDocument, Term};
use walkdir::WalkDir;

use crate::IndexError;

pub(crate) const INDEX_SUBDIR: &str = "tantivy";
const HASHES_FILE: &str = "hashes.json";
const META_FILE: &str = "meta.json";
const WRITER_MEMORY_BUDGET: usize = 50_000_000;

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct IndexStats {
    pub total: usize,
    pub indexed: usize,
    pub skipped: usize,
    pub removed: usize,
    pub duration_ms: u64,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct IndexStatus {
    pub exists: bool,
    pub docs: usize,
    pub skills_root: Option<String>,
    pub last_built_unix: Option<u64>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
struct Meta {
    skills_root: String,
    built_at_unix: u64,
}

/// Schema fields used by the tantivy index.
pub(crate) struct Fields {
    pub name: Field,
    pub description: Field,
    pub triggers: Field,
    pub body: Field,
    pub path: Field,
    pub dir_hash: Field,
    pub related: Field,
}

impl Fields {
    pub(crate) fn from_schema(schema: &Schema) -> Result<Self, IndexError> {
        let get = |name: &str| -> Result<Field, IndexError> {
            schema
                .get_field(name)
                .map_err(|e| IndexError::Tantivy(e.to_string()))
        };
        Ok(Self {
            name: get("name")?,
            description: get("description")?,
            triggers: get("triggers")?,
            body: get("body")?,
            path: get("path")?,
            dir_hash: get("dir_hash")?,
            related: get("related")?,
        })
    }
}

/// Metadata stored alongside each indexed skill document.
#[derive(Debug, Clone)]
pub(crate) struct DocRecord {
    pub name: String,
    pub description: String,
    pub triggers: String,
    pub path: String,
    pub related: String,
}

pub(crate) fn build_schema() -> Schema {
    let mut builder = Schema::builder();
    builder.add_text_field("name", STRING | STORED);
    builder.add_text_field("description", TEXT | STORED);
    builder.add_text_field("triggers", TEXT | STORED);
    builder.add_text_field("body", TEXT);
    builder.add_text_field("path", STRING | STORED);
    builder.add_text_field("dir_hash", STRING | STORED);
    builder.add_text_field("related", TEXT | STORED);
    builder.build()
}

pub(crate) fn index_exists(index_dir: &Path) -> bool {
    index_dir.join(INDEX_SUBDIR).join("meta.json").is_file()
}

pub(crate) fn open_index(index_dir: &Path) -> Result<Index, IndexError> {
    if !index_exists(index_dir) {
        return Err(IndexError::NotIndexed(format!(
            "no index built at {}",
            index_dir.display()
        )));
    }
    Ok(Index::open_in_dir(index_dir.join(INDEX_SUBDIR))?)
}

pub(crate) fn record_from_doc(doc: &TantivyDocument, fields: &Fields) -> DocRecord {
    let text = |field: Field| -> String {
        doc.get_first(field)
            .and_then(|v| v.as_str().map(ToString::to_string))
            .unwrap_or_default()
    };
    DocRecord {
        name: text(fields.name),
        description: text(fields.description),
        triggers: text(fields.triggers),
        path: text(fields.path),
        related: text(fields.related),
    }
}

pub(crate) fn read_all_records(index: &Index) -> Result<Vec<DocRecord>, IndexError> {
    let reader = index.reader()?;
    let searcher = reader.searcher();
    let num_docs = searcher.num_docs();
    if num_docs == 0 {
        return Ok(Vec::new());
    }
    let fields = Fields::from_schema(&index.schema())?;
    let top = searcher.search(
        &AllQuery,
        &TopDocs::with_limit(num_docs as usize).order_by_score(),
    )?;
    let mut records = Vec::with_capacity(top.len());
    for (_, addr) in top {
        let doc: TantivyDocument = searcher.doc(addr)?;
        records.push(record_from_doc(&doc, &fields));
    }
    Ok(records)
}

struct ScannedSkill {
    path: String,
    hash: String,
    manifest: SkillManifest,
}

fn is_skipped_dir(entry: &walkdir::DirEntry) -> bool {
    if entry.depth() == 0 || !entry.file_type().is_dir() {
        return false;
    }
    let name = entry.file_name().to_string_lossy();
    name.starts_with('_') || matches!(name.as_ref(), ".git" | ".harbor" | "node_modules")
}

pub fn build_index(skills_root: &Path, index_dir: &Path) -> Result<IndexStats, IndexError> {
    let start = Instant::now();
    if !skills_root.is_dir() {
        return Err(IndexError::Other(format!(
            "skills root not found: {}",
            skills_root.display()
        )));
    }

    let mut dirs: Vec<PathBuf> = Vec::new();
    for entry in WalkDir::new(skills_root)
        .follow_links(false)
        .into_iter()
        .filter_entry(|e| !is_skipped_dir(e))
    {
        let entry =
            entry.map_err(|e| IndexError::Other(format!("walk {}: {e}", skills_root.display())))?;
        if entry.file_type().is_dir() && entry.path().join(SKILL_FILE_NAME).is_file() {
            dirs.push(entry.into_path());
        }
    }
    dirs.sort();
    let total = dirs.len();

    let mut invalid = 0usize;
    let mut scanned: Vec<ScannedSkill> = Vec::new();
    for dir in &dirs {
        let manifest = match SkillManifest::from_path(dir) {
            Ok(manifest) => manifest,
            Err(_) => {
                invalid += 1;
                continue;
            }
        };
        let hash = hash_directory(dir).map_err(|e| IndexError::Other(e.to_string()))?;
        scanned.push(ScannedSkill {
            path: canonical_string(dir),
            hash,
            manifest,
        });
    }

    let hashes_path = index_dir.join(HASHES_FILE);
    let old_hashes = load_hashes(&hashes_path)?;
    let current_paths: HashSet<String> = scanned.iter().map(|s| s.path.clone()).collect();
    let removed_paths: Vec<String> = old_hashes
        .keys()
        .filter(|path| !current_paths.contains(*path))
        .cloned()
        .collect();

    let mut skipped = invalid;
    let mut to_index: Vec<&ScannedSkill> = Vec::new();
    for skill in &scanned {
        if old_hashes.get(&skill.path).map(String::as_str) == Some(skill.hash.as_str()) {
            skipped += 1;
        } else {
            to_index.push(skill);
        }
    }

    let fresh = !index_exists(index_dir);
    let tantivy_dir = index_dir.join(INDEX_SUBDIR);
    std::fs::create_dir_all(&tantivy_dir)?;
    let index = if fresh {
        Index::create_in_dir(&tantivy_dir, build_schema())?
    } else {
        Index::open_in_dir(&tantivy_dir)?
    };

    let fields = Fields::from_schema(&index.schema())?;
    let indexed = to_index.len();
    let removed = removed_paths.len();
    if fresh || indexed > 0 || removed > 0 {
        let names: Vec<String> = scanned
            .iter()
            .map(|s| s.manifest.name.to_lowercase())
            .collect();
        let mut writer = index.writer(WRITER_MEMORY_BUDGET)?;
        for path in &removed_paths {
            writer.delete_term(Term::from_field_text(fields.path, path));
        }
        for skill in &to_index {
            writer.delete_term(Term::from_field_text(fields.path, &skill.path));
            let related = related_for(skill, &names);
            let mut doc = TantivyDocument::default();
            doc.add_text(fields.name, &skill.manifest.name);
            doc.add_text(fields.description, &skill.manifest.description);
            doc.add_text(fields.triggers, skill.manifest.triggers.join(" "));
            doc.add_text(fields.body, &skill.manifest.body);
            doc.add_text(fields.path, &skill.path);
            doc.add_text(fields.dir_hash, &skill.hash);
            doc.add_text(fields.related, &related);
            writer.add_document(doc)?;
        }
        writer.commit()?;
    }
    drop(index);

    let mut new_hashes: BTreeMap<String, String> = BTreeMap::new();
    for skill in &scanned {
        new_hashes.insert(skill.path.clone(), skill.hash.clone());
    }
    write_json(&hashes_path, &new_hashes)?;

    let meta = Meta {
        skills_root: canonical_string(skills_root),
        built_at_unix: skillharbor_core::now_unix(),
    };
    write_json(&index_dir.join(META_FILE), &meta)?;

    Ok(IndexStats {
        total,
        indexed,
        skipped,
        removed,
        duration_ms: start.elapsed().as_millis() as u64,
    })
}

pub fn index_status(index_dir: &Path) -> Result<IndexStatus, IndexError> {
    if !index_exists(index_dir) {
        return Ok(IndexStatus {
            exists: false,
            docs: 0,
            skills_root: None,
            last_built_unix: None,
        });
    }
    let index = open_index(index_dir)?;
    let reader = index.reader()?;
    let docs = reader.searcher().num_docs() as usize;
    let meta: Option<Meta> = std::fs::read_to_string(index_dir.join(META_FILE))
        .ok()
        .and_then(|text| serde_json::from_str(&text).ok());
    Ok(IndexStatus {
        exists: true,
        docs,
        skills_root: meta.as_ref().map(|m| m.skills_root.clone()),
        last_built_unix: meta.map(|m| m.built_at_unix),
    })
}

fn related_for(skill: &ScannedSkill, names: &[String]) -> String {
    let mut text = String::new();
    text.push_str(&skill.manifest.body);
    text.push(' ');
    text.push_str(&skill.manifest.triggers.join(" "));
    text.push(' ');
    text.push_str(&skill.manifest.description);
    let text = text.to_lowercase();
    let own = skill.manifest.name.to_lowercase();
    let mut found: Vec<&str> = names
        .iter()
        .filter(|name| **name != own && mentions_whole_token(&text, name))
        .map(String::as_str)
        .collect();
    found.sort_unstable();
    found.dedup();
    found.join(" ")
}

fn mentions_whole_token(haystack: &str, needle: &str) -> bool {
    if needle.is_empty() {
        return false;
    }
    haystack.match_indices(needle).any(|(idx, _)| {
        let before = haystack[..idx]
            .chars()
            .next_back()
            .is_none_or(|c| !c.is_alphanumeric());
        let after = haystack[idx + needle.len()..]
            .chars()
            .next()
            .is_none_or(|c| !c.is_alphanumeric());
        before && after
    })
}

pub(crate) fn canonical_string(path: &Path) -> String {
    let resolved = std::fs::canonicalize(path).unwrap_or_else(|_| path.to_path_buf());
    let text = resolved.to_string_lossy().into_owned();
    #[cfg(windows)]
    if let Some(rest) = text.strip_prefix(r"\\?\") {
        return rest.to_string();
    }
    text
}

fn load_hashes(path: &Path) -> Result<BTreeMap<String, String>, IndexError> {
    if !path.is_file() {
        return Ok(BTreeMap::new());
    }
    let text = std::fs::read_to_string(path)?;
    Ok(serde_json::from_str(&text)?)
}

fn write_json<T: Serialize>(path: &Path, value: &T) -> Result<(), IndexError> {
    let text = serde_json::to_string_pretty(value)?;
    std::fs::write(path, text)?;
    Ok(())
}
