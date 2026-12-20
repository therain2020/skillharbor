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
struct AuditArgs {
    source: String,
}

#[derive(Debug, serde::Deserialize, schemars::JsonSchema)]
struct InstallArgs {
    source: String,
    scope: Option<String>,
    agent: Option<String>,
}

#[derive(Debug, serde::Deserialize, schemars::JsonSchema)]
struct LoadArgs {
    name: String,
}

#[derive(Clone)]
pub struct SkillharborServer {
    cfg: Arc<ServerConfig>,
}

impl SkillharborServer {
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
impl SkillharborServer {
    #[tool(description = "Search indexed skills (metadata only, budgeted)")]
    async fn skill_search(
        &self,
        Parameters(args): Parameters<SearchArgs>,
    ) -> Result<CallToolResult, McpError> {
        tool_result(ops::op_search(&self.cfg, &args.query, args.k))
    }

    #[tool(description = "Statically audit a skill from a local path or GitHub repo")]
    async fn skill_audit(
        &self,
        Parameters(args): Parameters<AuditArgs>,
    ) -> Result<CallToolResult, McpError> {
        tool_result(ops::op_audit(&self.cfg, &args.source))
    }

    #[tool(description = "Audit, policy-check and install a skill into agent skill directories")]
    async fn skill_install(
        &self,
        Parameters(args): Parameters<InstallArgs>,
    ) -> Result<CallToolResult, McpError> {
        tool_result(ops::op_install(
            &self.cfg,
            &args.source,
            args.scope.as_deref(),
            args.agent.as_deref(),
        ))
    }

    #[tool(description = "Load an installed skill's SKILL.md content and metadata")]
    async fn skill_load(
        &self,
        Parameters(args): Parameters<LoadArgs>,
    ) -> Result<CallToolResult, McpError> {
        tool_result(ops::op_load(&self.cfg, &args.name))
    }

    #[tool(description = "List skills installed in the project lockfile")]
    async fn skill_list(&self) -> Result<CallToolResult, McpError> {
        tool_result(ops::op_list(&self.cfg))
    }
}

#[tool_handler(
    name = "skillharbor",
    version = "0.0.8",
    instructions = "Skill supply-chain tools: search, audit, install, load, list."
)]
impl ServerHandler for SkillharborServer {}

/// Serve the MCP protocol over stdin/stdout until the client disconnects.
pub async fn serve_stdio(cfg: ServerConfig) -> Result<(), Box<dyn std::error::Error>> {
    let server = SkillharborServer::new(cfg);
    let service = server.serve(stdio()).await?;
    service.waiting().await?;
    Ok(())
}
