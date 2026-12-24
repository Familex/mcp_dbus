use async_trait::async_trait;
use rust_mcp_sdk::schema::schema_utils::CallToolError;
use rust_mcp_sdk::schema::{
    CallToolRequest, CallToolResult, ListToolsRequest, ListToolsResult, RpcError,
};
use rust_mcp_sdk::{McpServer, mcp_server::ServerHandler};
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
        _: ListToolsRequest,
        _: Arc<dyn McpServer>,
    ) -> std::result::Result<ListToolsResult, RpcError> {
        Ok(ListToolsResult {
            meta: None,
            next_cursor: None,
            tools: DBusTools::tools_for_bus(self.bus),
        })
    }

    /// Handle tool call requests
    async fn handle_call_tool_request(
        &self,
        request: CallToolRequest,
        _: Arc<dyn McpServer>,
    ) -> std::result::Result<CallToolResult, CallToolError> {
        let params = DBusTools::try_from(request.params).map_err(CallToolError::new)?;

        match params {
            DBusTools::DBusMethod(tool) => tool.call_tool(self.bus).await,
        }
    }
}
