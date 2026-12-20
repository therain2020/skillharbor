use std::cmp::Ordering;
use std::collections::HashMap;
use std::path::Path;

use serde::{Deserialize, Serialize};
use tantivy::collector::TopDocs;
use tantivy::query::{BooleanQuery, BoostQuery, Occur, Query, QueryParser, TermQuery};
use tantivy::schema::{Field, IndexRecordOption};
use tantivy::{Index, Searcher, TantivyDocument, Term};

use crate::embed::{dense_ranked_names, rrf_fuse, ApiEmbedder};
use crate::index::{open_index, record_from_doc, DocRecord, Fields};
use crate::rerank::rerank_scores;
use crate::IndexError;

pub const RERANK_TEXT_LIMIT: usize = 600;
pub const DESCRIPTION_PREVIEW_LIMIT: usize = 240;
pub const DENSE_TOP: usize = 50;
pub const RRF_K: usize = 60;

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct Hit {
    pub name: String,
    pub description: String,
    pub score: f32,
    pub path: String,
    pub strategy: String,
}

#[derive(Debug, Clone)]
pub struct SearchOptions {
    pub k: usize,
    pub use_dense: bool,
    pub use_rerank: bool,
}

impl Default for SearchOptions {
    fn default() -> Self {
        Self {
            k: 10,
            use_dense: true,
            use_rerank: true,
        }
    }
}

pub fn search(index_dir: &Path, query: &str, k: usize) -> Result<Vec<Hit>, IndexError> {
    let opts = SearchOptions {
        k,
        use_dense: ApiEmbedder::from_env().is_some(),
        use_rerank: true,
    };
    full_search(index_dir, query, &opts)
}

pub fn full_search(
    index_dir: &Path,
    query: &str,
    opts: &SearchOptions,
) -> Result<Vec<Hit>, IndexError> {
    let index = open_index(index_dir)?;
    if opts.k == 0 || query.trim().is_empty() {
        return Ok(Vec::new());
    }
    let pool = if opts.use_dense || opts.use_rerank {
        opts.k.max(DENSE_TOP)
    } else {
        opts.k
    };
    let bm25 = bm25_ranked(&index, query, pool)?;
    let dense = if opts.use_dense {
        dense_ranked_names(index_dir, query, DENSE_TOP)
    } else {
        None
    };
    let hybrid = dense.is_some();

    let mut candidates: Vec<(DocRecord, f32)> = if let Some(dense_names) = dense {
        let bm25_names: Vec<String> = bm25.iter().map(|(_, d)| d.name.clone()).collect();
        let fused = rrf_fuse(&bm25_names, &dense_names, RRF_K);
        let mut bm25_map: HashMap<String, DocRecord> = bm25
            .into_iter()
            .map(|(_, doc)| (doc.name.clone(), doc))
            .collect();
        let reader = index.reader()?;
        let searcher = reader.searcher();
        let fields = Fields::from_schema(&index.schema())?;
        let mut out = Vec::with_capacity(fused.len());
        for (name, score) in fused {
            let record = match bm25_map.remove(&name) {
                Some(doc) => Some(doc),
                None => doc_by_name(&searcher, &fields, &name)?,
            };
            if let Some(doc) = record {
                out.push((doc, score));
            }
        }
        out
    } else {
        bm25.into_iter().map(|(score, doc)| (doc, score)).collect()
    };

    let mut reranked = false;
    if opts.use_rerank && !candidates.is_empty() {
        let texts: Vec<String> = candidates.iter().map(|(doc, _)| rerank_text(doc)).collect();
        let scores = rerank_scores(query, &texts);
        if scores.len() == candidates.len() {
            for (candidate, score) in candidates.iter_mut().zip(scores) {
                candidate.1 = score;
            }
            reranked = true;
        }
    }

    let mut strategy = if hybrid {
        "hybrid".to_string()
    } else {
        "bm25".to_string()
    };
    if reranked {
        strategy.push_str("+rerank");
    }

    candidates.sort_by(|a, b| b.1.partial_cmp(&a.1).unwrap_or(Ordering::Equal));
    candidates.truncate(opts.k);
    Ok(candidates
        .into_iter()
        .map(|(doc, score)| Hit {
            name: doc.name,
            description: preview_description(&doc.description),
            score,
            path: doc.path,
            strategy: strategy.clone(),
        })
        .collect())
}

pub(crate) fn bm25_ranked(
    index: &Index,
    query: &str,
    limit: usize,
) -> Result<Vec<(f32, DocRecord)>, IndexError> {
    if limit == 0 {
        return Ok(Vec::new());
    }
    let sanitized = sanitize_query(query);
    if sanitized.is_empty() {
        return Ok(Vec::new());
    }
    let fields = Fields::from_schema(&index.schema())?;
    let query_obj = build_query(index, &fields, &sanitized);
    let reader = index.reader()?;
    let searcher = reader.searcher();
    let top = searcher.search(
        query_obj.as_ref(),
        &TopDocs::with_limit(limit).order_by_score(),
    )?;
    let mut out = Vec::with_capacity(top.len());
    for (score, addr) in top {
        let doc: TantivyDocument = searcher.doc(addr)?;
        out.push((score, record_from_doc(&doc, &fields)));
    }
    Ok(out)
}

fn build_query(index: &Index, fields: &Fields, sanitized: &str) -> Box<dyn Query> {
    let mut parser = QueryParser::for_index(
        index,
        vec![
            fields.name,
            fields.description,
            fields.triggers,
            fields.body,
        ],
    );
    parser.set_field_boost(fields.name, 3.0);
    parser.set_field_boost(fields.description, 2.0);
    parser.set_field_boost(fields.triggers, 2.0);
    parser.set_field_boost(fields.body, 1.0);
    match parser.parse_query(sanitized) {
        Ok(query) => query,
        Err(_) => fallback_query(fields, sanitized),
    }
}

fn fallback_query(fields: &Fields, sanitized: &str) -> Box<dyn Query> {
    let weighted: [(Field, f32); 4] = [
        (fields.name, 3.0),
        (fields.description, 2.0),
        (fields.triggers, 2.0),
        (fields.body, 1.0),
    ];
    let mut clauses: Vec<(Occur, Box<dyn Query>)> = Vec::new();
    for token in sanitized.split_whitespace() {
        let token = token.to_lowercase();
        for (field, boost) in weighted {
            let term = Term::from_field_text(field, &token);
            let term_query = TermQuery::new(term, IndexRecordOption::Basic);
            clauses.push((
                Occur::Should,
                Box::new(BoostQuery::new(Box::new(term_query), boost)),
            ));
        }
    }
    Box::new(BooleanQuery::new(clauses))
}

/// Strips all query-language syntax so arbitrary user input is safe to parse.
fn sanitize_query(query: &str) -> String {
    let mut out = String::with_capacity(query.len());
    let mut pending_space = false;
    for ch in query.chars() {
        if ch.is_alphanumeric() || ch == '_' {
            if pending_space && !out.is_empty() {
                out.push(' ');
            }
            pending_space = false;
            out.push(ch);
        } else {
            pending_space = true;
        }
    }
    out
}

pub(crate) fn doc_by_name(
    searcher: &Searcher,
    fields: &Fields,
    name: &str,
) -> Result<Option<DocRecord>, IndexError> {
    let term = Term::from_field_text(fields.name, name);
    let query = TermQuery::new(term, IndexRecordOption::Basic);
    let top = searcher.search(&query, &TopDocs::with_limit(1).order_by_score())?;
    let Some((_, addr)) = top.first() else {
        return Ok(None);
    };
    let doc: TantivyDocument = searcher.doc(*addr)?;
    Ok(Some(record_from_doc(&doc, fields)))
}

pub(crate) fn rerank_text(doc: &DocRecord) -> String {
    let text = format!("{}\n{}\n{}", doc.name, doc.triggers, doc.description);
    text.chars().take(RERANK_TEXT_LIMIT).collect()
}

pub(crate) fn preview_description(description: &str) -> String {
    let cleaned = description.replace(['\n', '\r'], " ");
    if cleaned.chars().count() > DESCRIPTION_PREVIEW_LIMIT {
        let mut truncated: String = cleaned
            .chars()
            .take(DESCRIPTION_PREVIEW_LIMIT - 3)
            .collect();
        truncated.push_str("...");
        truncated
    } else {
        cleaned
    }
}
