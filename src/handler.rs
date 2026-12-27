use async_trait::async_trait;
use rust_mcp_sdk::schema::schema_utils::CallToolError;
use rust_mcp_sdk::schema::{
    CallToolRequestParams, ListToolsResult, ListToolsResultCacheScope, PaginatedRequestParams,
    RpcError, ServerResult,
};
use rust_mcp_sdk::{McpServer, RequestContext, mcp_server::ServerHandler};
use std::sync::Arc;

use crate::Bus;
use crate::tools::DBusTools;

pub struct DBusHandler {
    bus: Option<Bus>,
}

impl DBusHandler {
    pub fn new(bus: Option<Bus>) -> Self {
        Self { bus }
    }
}

#[async_trait]
impl ServerHandler for DBusHandler {
    /// Handle list tool requests
    async fn handle_list_tools_request(
        &self,
        _: Option<PaginatedRequestParams>,
        _: &RequestContext,
        _: Arc<dyn McpServer>,
    ) -> std::result::Result<ListToolsResult, RpcError> {
        Ok(ListToolsResult {
            cache_scope: ListToolsResultCacheScope::Private,
            meta: None,
            next_cursor: None,
            result_type: "complete".to_string(),
            tools: DBusTools::tools_for_bus(self.bus),
            ttl_ms: 0,
        })
    }

    /// Handle tool call requests
    async fn handle_call_tool_request(
        &self,
        params: CallToolRequestParams,
        _: &RequestContext,
        _: Arc<dyn McpServer>,
    ) -> std::result::Result<ServerResult, CallToolError> {
        let params = DBusTools::try_from(params).map_err(CallToolError::new)?;

        match params {
            DBusTools::CallMethod(tool) => tool.call_tool(self.bus).await.map(ServerResult::from),
            DBusTools::CallMethodBatch(tool) => {
                tool.call_tool(self.bus).await.map(ServerResult::from)
            }
            DBusTools::ListMethods(tool) => tool.call_tool(self.bus).await.map(ServerResult::from),
            DBusTools::ListServices(tool) => tool.call_tool(self.bus).await.map(ServerResult::from),
        }
    }
}
