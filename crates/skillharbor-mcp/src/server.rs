//! MCP stdio server exposing exactly five skill tools.

use std::sync::Arc;

use rmcp::handler::server::wrapper::Parameters;
use rmcp::model::{CallToolResult, ContentBlock};
use rmcp::transport::stdio;
use rmcp::{tool, tool_handler, tool_router, ErrorData as McpError, ServerHandler, ServiceExt};

use crate::{ops, ServerConfig};

#[derive(Debug, serde::Deserialize, schemars::JsonSchema)]
struct SearchArgs {
    query: String,
    k: Option<u32>,
}

#[derive(Debug, serde::Deserialize, schemars::JsonSchema)]
struct LoadArgs {
    name: String,
}

#[derive(Debug, serde::Deserialize, schemars::JsonSchema)]
struct InstallArgs {
    name: String,
    scope: Option<String>,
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
}

impl HarborServer {
    pub fn new(cfg: ServerConfig) -> Self {
        Self { cfg: Arc::new(cfg) }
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
        description = "Search catalog skills by static BM25 over metadata (budgeted, metadata only)"
    )]
    async fn skill_search(
        &self,
        Parameters(args): Parameters<SearchArgs>,
    ) -> Result<CallToolResult, McpError> {
        tool_result(ops::op_search(
            &self.cfg,
            &args.query,
            args.k.unwrap_or(5) as usize,
        ))
    }

    #[tool(description = "Load a catalog skill's metadata and SKILL.md content on demand")]
    async fn skill_load(
        &self,
        Parameters(args): Parameters<LoadArgs>,
    ) -> Result<CallToolResult, McpError> {
        tool_result(ops::op_load(&self.cfg, &args.name))
    }

    #[tool(description = "Install a catalog skill into agent skill directories")]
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

    #[tool(description = "List skills installed in the project lockfile")]
    async fn skill_list(&self) -> Result<CallToolResult, McpError> {
        tool_result(ops::op_list(&self.cfg))
    }

    #[tool(description = "Report a missing skill gap for the harbor maintainers")]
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
    version = "0.0.10",
    instructions = "Intranet skill harbor: search metadata, load on demand, install, list, report gaps. Never dump more than needed."
)]
impl ServerHandler for HarborServer {}

/// Serve the MCP protocol over stdin/stdout until the client disconnects.
pub async fn serve_stdio(cfg: ServerConfig) -> Result<(), Box<dyn std::error::Error>> {
    let server = HarborServer::new(cfg);
    let service = server.serve(stdio()).await?;
    service.waiting().await?;
    Ok(())
}
