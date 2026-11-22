use std::net::SocketAddr;

use axum::Router;
use iced::futures::channel::mpsc::Sender;
use rig_core::tool::PortableTool;
use rmcp::{
    ErrorData as McpError, ServerHandler,
    handler::server::{router::tool::ToolRouter, wrapper::Parameters},
    model::*,
    schemars, tool, tool_handler, tool_router,
    transport::streamable_http_server::{
        StreamableHttpServerConfig, StreamableHttpService, session::local::LocalSessionManager,
    },
};
use serde::Deserialize;
use tracing::{error, info, warn};

use crate::core::agent_tools::{
    ConnectToDatabase, DescribeTable, ExecuteSql, ExplainQuery, ListConnections, ListSchemas,
    ListTables, ShowTableStats,
    connect_to_database::ConnectToDatabaseArgs,
    describe_table::DescribeTableArgs,
    execute_sql::ExecuteSqlArgs,
    explain_query::ExplainQueryArgs,
    list_connections::ListConnectionsArgs,
    list_schemas::ListSchemasArgs,
    list_tables::ListTablesArgs,
    show_table_stats::ShowTableStatsArgs,
};
use crate::core::database_keeper::DatabaseKeeperMessage;

pub const DEFAULT_MCP_PORT: u16 = 7432;

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum McpServerStatus {
    Stopped,
    Running,
    Error(String),
}

#[derive(Debug, Deserialize, schemars::JsonSchema)]
pub struct ConnectInput {
    #[schemars(description = "The name of the saved database connection or its id")]
    pub database_name: String,
}

#[derive(Debug, Deserialize, schemars::JsonSchema)]
pub struct DatabaseInput {
    #[schemars(description = "The name of the connected database")]
    pub database_name: String,
}

#[derive(Debug, Deserialize, schemars::JsonSchema)]
pub struct SchemaInput {
    #[schemars(description = "The name of the connected database")]
    pub database_name: String,
    #[schemars(description = "The schema name (e.g. 'public')")]
    pub schema: String,
}

#[derive(Debug, Deserialize, schemars::JsonSchema)]
pub struct TableInput {
    #[schemars(description = "The name of the connected database")]
    pub database_name: String,
    #[schemars(description = "The schema containing the table (e.g. 'public')")]
    pub schema: String,
    #[schemars(description = "The table name")]
    pub table: String,
}

#[derive(Debug, Deserialize, schemars::JsonSchema)]
pub struct SqlInput {
    #[schemars(description = "The name of the connected database")]
    pub database_name: String,
    #[schemars(description = "The SQL query to execute or explain")]
    pub sql: String,
}

#[derive(Clone)]
pub struct PgeruMcpServer {
    db_actor: Sender<DatabaseKeeperMessage>,
    tool_router: ToolRouter<Self>,
}

fn tool_output(res: Result<String, crate::core::agent_tools::ToolError>) -> Result<CallToolResult, McpError> {
    match res {
        Ok(text) => Ok(CallToolResult::success(vec![ContentBlock::text(text)])),
        Err(err) => Ok(CallToolResult::error(vec![ContentBlock::text(err.to_string())])),
    }
}

#[tool_router]
impl PgeruMcpServer {
    pub fn new(db_actor: Sender<DatabaseKeeperMessage>) -> Self {
        Self {
            db_actor,
            tool_router: Self::tool_router(),
        }
    }

    #[tool(
        description = "List all saved PostgreSQL connection configurations in pgeru. Returns a JSON object with 'connections' containing each connection's id, name, and database.",
        annotations(read_only_hint = true, open_world_hint = false)
    )]
    async fn list_connections(&self) -> Result<CallToolResult, McpError> {
        let tool = ListConnections::new(self.db_actor.clone());
        tool_output(tool.call(ListConnectionsArgs {}).await)
    }

    #[tool(
        description = "Connect to a saved PostgreSQL database by its name or id. Call list_connections first to see available connections.",
        annotations(read_only_hint = false, idempotent_hint = true, open_world_hint = false)
    )]
    async fn connect_to_database(
        &self,
        Parameters(input): Parameters<ConnectInput>,
    ) -> Result<CallToolResult, McpError> {
        let tool = ConnectToDatabase::new(self.db_actor.clone());
        tool_output(
            tool.call(ConnectToDatabaseArgs {
                database_name: input.database_name,
            })
            .await,
        )
    }

    #[tool(
        description = "List all non-system schemas in a connected PostgreSQL database.",
        annotations(read_only_hint = true, open_world_hint = false)
    )]
    async fn list_schemas(
        &self,
        Parameters(input): Parameters<DatabaseInput>,
    ) -> Result<CallToolResult, McpError> {
        let tool = ListSchemas::new(self.db_actor.clone());
        tool_output(
            tool.call(ListSchemasArgs {
                database_name: input.database_name,
            })
            .await,
        )
    }

    #[tool(
        description = "List all base tables in a given schema of a connected PostgreSQL database.",
        annotations(read_only_hint = true, open_world_hint = false)
    )]
    async fn list_tables(
        &self,
        Parameters(input): Parameters<SchemaInput>,
    ) -> Result<CallToolResult, McpError> {
        let tool = ListTables::new(self.db_actor.clone());
        tool_output(
            tool.call(ListTablesArgs {
                database_name: input.database_name,
                schema: input.schema,
            })
            .await,
        )
    }

    #[tool(
        description = "Describe a table's columns, data types, nullability, defaults, primary key, and indexes.",
        annotations(read_only_hint = true, open_world_hint = false)
    )]
    async fn describe_table(
        &self,
        Parameters(input): Parameters<TableInput>,
    ) -> Result<CallToolResult, McpError> {
        let tool = DescribeTable::new(self.db_actor.clone());
        tool_output(
            tool.call(DescribeTableArgs {
                database_name: input.database_name,
                schema: input.schema,
                table: input.table,
            })
            .await,
        )
    }

    #[tool(
        description = "Execute a SQL query against a connected PostgreSQL database. Results are capped at 50 rows and returned as JSON with columns, rows, rows_affected, and truncated.",
        annotations(read_only_hint = false, destructive_hint = true, open_world_hint = false)
    )]
    async fn execute_sql(
        &self,
        Parameters(input): Parameters<SqlInput>,
    ) -> Result<CallToolResult, McpError> {
        let tool = ExecuteSql::new(self.db_actor.clone());
        tool_output(
            tool.call(ExecuteSqlArgs {
                database_name: input.database_name,
                sql: input.sql,
            })
            .await,
        )
    }

    #[tool(
        description = "Get the PostgreSQL query execution plan using EXPLAIN (FORMAT JSON) without executing the query.",
        annotations(read_only_hint = true, open_world_hint = false)
    )]
    async fn explain_query(
        &self,
        Parameters(input): Parameters<SqlInput>,
    ) -> Result<CallToolResult, McpError> {
        let tool = ExplainQuery::new(self.db_actor.clone());
        tool_output(
            tool.call(ExplainQueryArgs {
                database_name: input.database_name,
                sql: input.sql,
            })
            .await,
        )
    }

    #[tool(
        description = "Get table statistics including estimated row count, total size, table size, and index size.",
        annotations(read_only_hint = true, open_world_hint = false)
    )]
    async fn show_table_stats(
        &self,
        Parameters(input): Parameters<TableInput>,
    ) -> Result<CallToolResult, McpError> {
        let tool = ShowTableStats::new(self.db_actor.clone());
        tool_output(
            tool.call(ShowTableStatsArgs {
                database_name: input.database_name,
                schema: input.schema,
                table: input.table,
            })
            .await,
        )
    }
}

#[tool_handler(router = self.tool_router)]
impl ServerHandler for PgeruMcpServer {
    fn get_info(&self) -> ServerConfig {
        ServerConfig::new(ServerCapabilities::builder().enable_tools().build())
            .with_server_info(Implementation::new("pgeru", env!("CARGO_PKG_VERSION")))
            .with_instructions(
                "pgeru PostgreSQL MCP server. Start with list_connections to see saved databases, \
                 call connect_to_database if a database is not yet connected, then use list_schemas, \
                 list_tables, describe_table, show_table_stats, explain_query, and execute_sql.",
            )
    }
}

pub async fn serve(
    db_actor: Sender<DatabaseKeeperMessage>,
    port: u16,
    mut on_status: impl FnMut(McpServerStatus),
) {
    let config = StreamableHttpServerConfig::default();

    let service = StreamableHttpService::new(
        move || Ok(PgeruMcpServer::new(db_actor.clone())),
        LocalSessionManager::default().into(),
        config,
    );

    let router = Router::new().nest_service("/mcp", service);
    let addr = SocketAddr::from(([127, 0, 0, 1], port));

    match tokio::net::TcpListener::bind(addr).await {
        Ok(listener) => {
            info!("MCP HTTP server listening on http://{addr}/mcp");
            on_status(McpServerStatus::Running);
            if let Err(err) = axum::serve(listener, router).await {
                error!("MCP HTTP server error: {err}");
                on_status(McpServerStatus::Error(err.to_string()));
            }
        }
        Err(err) => {
            warn!("Failed to bind MCP HTTP server on http://{addr}/mcp: {err}");
            on_status(McpServerStatus::Error(err.to_string()));
        }
    }
}
