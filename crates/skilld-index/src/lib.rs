//! Skill retrieval: BM25 + dense fusion, rerank, routing and token budgeting.

pub mod embed;
pub mod index;
pub mod rerank;
pub mod route;
pub mod search;

pub use index::{build_index, index_status, IndexStats, IndexStatus};
pub use route::{route, RouteOptions, RouteResult, RoutedSkill};
pub use search::{full_search, search, Hit, SearchOptions};

#[derive(Debug, thiserror::Error)]
pub enum IndexError {
    #[error("io error: {0}")]
    Io(#[from] std::io::Error),

    #[error("json error: {0}")]
    Json(#[from] serde_json::Error),

    #[error("tantivy error: {0}")]
    Tantivy(String),

    #[error("manifest error: {0}")]
    Manifest(String),

    #[error("http error: {0}")]
    Http(String),

    #[error("index not built: {0}")]
    NotIndexed(String),

    #[error("{0}")]
    Other(String),
}

impl From<tantivy::TantivyError> for IndexError {
    fn from(err: tantivy::TantivyError) -> Self {
        Self::Tantivy(err.to_string())
    }
}
