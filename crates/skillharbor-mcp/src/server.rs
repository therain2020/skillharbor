//! MCP stdio server exposing exactly five skill tools.

use std::sync::Arc;

use rmcp::handler::server::wrapper::Parameters;
use rmcp::model::{CallToolResult, ContentBlock};
use rmcp::transport::stdio;
use rmcp::{tool, tool_handler, tool_router, ErrorData as McpError, ServerHandler, ServiceExt};

use crate::refresh::CatalogRefresher;
use crate::{ops, ServerConfig};

#[derive(Debug, serde::Deserialize, schemars::JsonSchema)]
struct SearchArgs {
    query: String,
    k: Option<u32>,
    /// Optional governance tier filter: `corp` | `dept` | `team` | `local`
    tier: Option<String>,
}

#[derive(Debug, serde::Deserialize, schemars::JsonSchema)]
struct LoadArgs {
    name: String,
}

#[derive(Debug, serde::Deserialize, schemars::JsonSchema)]
struct InstallArgs {
    name: String,
    scope: Option<String>,
    /// Target agent adapter: `copilot` | `opencode` | `claude` | `codex` | `every` | `all`
    agent: Option<String>,
}

#[derive(Debug, serde::Deserialize, schemars::JsonSchema)]
struct ReportGapArgs {
    query: String,
    reason: Option<String>,
}

#[derive(Clone)]
pub struct HarborServer {
    cfg: Arc<ServerConfig>,
    refresher: Arc<CatalogRefresher>,
}

impl HarborServer {
    pub fn new(cfg: ServerConfig) -> Self {
        let refresher = Arc::new(CatalogRefresher::from_config(&cfg));
        Self {
            cfg: Arc::new(cfg),
            refresher,
        }
    }

    pub fn refresher(&self) -> Arc<CatalogRefresher> {
        Arc::clone(&self.refresher)
    }
}

fn tool_result(res: Result<serde_json::Value, String>) -> Result<CallToolResult, McpError> {
    Ok(match res {
        Ok(value) => CallToolResult::structured(value),
        Err(message) => CallToolResult::error(vec![ContentBlock::text(message)]),
    })
}

#[tool_router]
impl HarborServer {
    #[tool(
        description = "Search central and adopted local skills by static BM25 over metadata (300-token hard budget, returns [Corp-Audited]/[Dept-Audited]/[Team-Local]/[Local-Adopted] badges)"
    )]
    async fn skill_search(
        &self,
        Parameters(args): Parameters<SearchArgs>,
    ) -> Result<CallToolResult, McpError> {
        self.refresher.spawn_if_due();
        tool_result(ops::op_search_with_tier(
            &self.cfg,
            &args.query,
            args.k.unwrap_or(5) as usize,
            args.tier.as_deref(),
        ))
    }

    #[tool(
        description = "Load a skill's SKILL.md body on demand. Check `recommended_action`: execute prompt-only skills directly without installing to avoid host directory context bloat"
    )]
    async fn skill_load(
        &self,
        Parameters(args): Parameters<LoadArgs>,
    ) -> Result<CallToolResult, McpError> {
        self.refresher.spawn_if_due();
        tool_result(ops::op_load(&self.cfg, &args.name))
    }

    #[tool(
        description = "Install a skill into host agent directories (.github/skills, .opencode/skills, .claude/skills, .agents/skills) when bundled scripts are required or the user requests persistent install"
    )]
    async fn skill_install(
        &self,
        Parameters(args): Parameters<InstallArgs>,
    ) -> Result<CallToolResult, McpError> {
        tool_result(ops::op_install(
            &self.cfg,
            &args.name,
            args.scope.as_deref(),
            args.agent.as_deref(),
        ))
    }

    #[tool(
        description = "List resident installed skills, adopted zero-context local skills, and host context bloat warnings"
    )]
    async fn skill_list(&self) -> Result<CallToolResult, McpError> {
        self.refresher.spawn_if_due();
        tool_result(ops::op_list(&self.cfg))
    }

    #[tool(description = "Report a missing skill gap for the skillharbor maintainers")]
    async fn skill_report_gap(
        &self,
        Parameters(args): Parameters<ReportGapArgs>,
    ) -> Result<CallToolResult, McpError> {
        tool_result(ops::op_report_gap(
            &self.cfg,
            &args.query,
            args.reason.as_deref(),
        ))
    }
}

#[tool_handler(
    name = "skillharbor",
    version = "1.0.0",
    instructions = "Enterprise intranet skillharbor: search metadata first (<=300 tokens), show trust badges ([Corp-Audited]/[Dept-Audited]/[Team-Local]), load only 1 matched skill body, execute prompt-only skills directly without installing to prevent host context bloat, and report gaps cleanly."
)]
impl ServerHandler for HarborServer {}

/// Serve the MCP protocol over stdin/stdout until the client disconnects.
pub async fn serve_stdio(cfg: ServerConfig) -> Result<(), Box<dyn std::error::Error>> {
    let server = HarborServer::new(cfg);
    let refresher = server.refresher();
    tokio::spawn(async move {
        let _ = refresher.spawn_if_due();
    });
    let service = server.serve(stdio()).await?;
    service.waiting().await?;
    Ok(())
}
