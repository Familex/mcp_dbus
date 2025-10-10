use rust_mcp_sdk::{
    macros::{JsonSchema, mcp_tool},
    schema::{CallToolResult, TextContent, schema_utils::CallToolError},
    tool_box,
};
use zbus::connection::Connection;
use zvariant::Structure;

#[mcp_tool(
    name = "call_dbus_method",
    description = "Call a method on the system D-Bus",
    title = "Call D-Bus Method"
)]
#[derive(Debug, serde::Deserialize, serde::Serialize, JsonSchema)]
pub struct DBusMethod {
    /// The D-Bus service name.
    service: String,
    /// The D-Bus object path.
    object_path: String,
    /// The D-Bus interface name.
    interface: String,
    /// The D-Bus method name.
    method: String,
    /// The D-Bus method arguments.
    ///
    /// Arguments are specified as strings in the format `"type:value"`.
    /// For example, `"string:hello"`, `"array:string:hello,world"`,
    /// `"dict:string:string:key1,value1,key2,value2"`, or
    /// `"variant:string:hello"`.
    args: Vec<String>,
}

impl DBusMethod {
    #[tracing::instrument(skip(self))]
    pub async fn call_tool(&self) -> Result<CallToolResult, CallToolError> {
        let _span = tracing::span!(tracing::Level::TRACE, "call_dbus_method",);
        let _enter = _span.enter();

        // Open a connection.
        let connection = Connection::system().await.map_err(|e| {
            tracing::error!(error = e.to_string(), "Failed to connect to D-Bus");
            CallToolError::from_message(format!("Failed to connect to D-Bus: {}", e))
        })?;

        // Parse the body from the arguments.
        let span = tracing::span!(tracing::Level::TRACE, "build_body");
        let _enter = span.enter();
        let body_args = self.args.iter().map(|a| a.as_str()).collect::<Vec<&str>>();
        let body = if body_args.is_empty() {
            None
        } else {
            Some(super::build_body(body_args).map_err(|e| {
                tracing::error!(error = e.to_string(), "Failed to build body");
                CallToolError::from_message(format!("Failed to build body: {}", e))
            })?)
        };
        drop(_enter);

        let result = if let Some(ref body) = body {
            let span = tracing::span!(tracing::Level::TRACE, "call_method_with_body");
            let _enter = span.enter();

            let result = connection
                .call_method(
                    Some(self.service.as_str()),
                    self.object_path.as_str(),
                    Some(self.interface.as_str()),
                    self.method.as_str(),
                    body,
                )
                .await
                .map_err(|e| {
                    tracing::error!(error = e.to_string(), "Failed to call method");
                    CallToolError::from_message(format!("Failed to call method {}", e))
                })?;
            drop(_enter);
            result
        } else {
            let span = tracing::span!(tracing::Level::TRACE, "call_method_without_body");
            let _enter = span.enter();

            let result = connection
                .call_method(
                    Some(self.service.as_str()),
                    self.object_path.as_str(),
                    Some(self.interface.as_str()),
                    self.method.as_str(),
                    &(),
                )
                .await
                .map_err(|e| {
                    tracing::error!(error = e.to_string(), "Failed to call method");
                    CallToolError::from_message(format!("Failed to call method {}", e))
                })?;
            drop(_enter);
            result
        };

        // Unpack the result body.
        let span = tracing::span!(tracing::Level::TRACE, "deserialize_result_body");
        let _enter = span.enter();

        let result_body = result.body().clone();
        let response = result_body.deserialize::<Structure>().map_err(|e| {
            tracing::error!(error = e.to_string(), "Failed to deserialize response");
            CallToolError::from_message(format!("Failed to deserialize response {}", e))
        })?;
        drop(_enter);

        // Convert the response to a JSON object.
        let span = tracing::span!(tracing::Level::TRACE, "convert_response_to_json");
        let _enter = span.enter();

        let response_json = serde_json::to_value(&response.fields()[0]).map_err(|e| {
            tracing::error!(error = e.to_string(), "Failed to convert response to JSON");
            CallToolError::from_message(format!("Failed to convert response to JSON {}", e))
        })?;
        drop(_enter);

        Ok(CallToolResult::text_content(vec![TextContent::from(
            response_json.to_string(),
        )]))
    }
}

tool_box!(DBusTools, [DBusMethod]);
