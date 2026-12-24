use rust_mcp_sdk::{
    macros::{JsonSchema, mcp_tool},
    schema::{CallToolResult, TextContent, Tool, schema_utils::CallToolError},
    tool_box,
};
use zbus::{Connection, Structure};

use crate::Bus;

#[mcp_tool(
    name = "call_dbus_method",
    description = "Call a method on the session or system D-Bus",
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
    /// The D-Bus bus to use: "session" or "system".
    bus: Option<String>,
    /// The D-Bus method arguments.
    ///
    /// Arguments are specified as strings in the format `"type:value"`.
    /// For example, `"string:hello"`, `"array:string:hello,world"`,
    /// `"dict:string:string:key1,value1,key2,value2"`, or
    /// `"variant:string:hello"`.
    args: Vec<String>,
}

fn resolve_bus(server_bus: Option<Bus>, requested: Option<&str>) -> Result<Bus, String> {
    match (server_bus, requested) {
        (Some(locked), None) => Ok(locked),
        (Some(locked), Some(requested)) => {
            let requested = Bus::from_name(requested)?;
            if requested != locked {
                return Err(format!(
                    "This server is locked to the {} D-Bus; cannot use the {} D-Bus",
                    locked.name(),
                    requested.name()
                ));
            }
            Ok(locked)
        }
        (None, Some(requested)) => Bus::from_name(requested),
        (None, None) => {
            Err("Missing required 'bus' argument: expected 'session' or 'system'".to_string())
        }
    }
}

impl DBusMethod {
    #[tracing::instrument(skip(self))]
    pub async fn call_tool(
        &self,
        server_bus: Option<Bus>,
    ) -> Result<CallToolResult, CallToolError> {
        let _span = tracing::span!(tracing::Level::TRACE, "call_dbus_method",);
        let _enter = _span.enter();

        // Open a connection.
        let bus =
            resolve_bus(server_bus, self.bus.as_deref()).map_err(CallToolError::from_message)?;
        let connection = match bus {
            Bus::Session => Connection::session().await,
            Bus::System => Connection::system().await,
        }
        .map_err(|e| {
            tracing::error!(
                error = e.to_string(),
                bus = bus.name(),
                "Failed to connect to D-Bus"
            );
            CallToolError::from_message(format!("Failed to connect to {} D-Bus: {}", bus.name(), e))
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
        let response = if result_body.is_empty() {
            None
        } else {
            Some(result_body.deserialize::<Structure>().map_err(|e| {
                tracing::error!(error = e.to_string(), "Failed to deserialize response");
                CallToolError::from_message(format!("Failed to deserialize response {}", e))
            })?)
        };
        drop(_enter);

        // Convert the response to a JSON object.
        let span = tracing::span!(tracing::Level::TRACE, "convert_response_to_json");
        let _enter = span.enter();

        let response_json = match &response {
            Some(response) => serialize_response(response).map_err(|e| {
                tracing::error!(error = e.to_string(), "Failed to convert response to JSON");
                CallToolError::from_message(format!("Failed to convert response to JSON {}", e))
            })?,
            None => serde_json::Value::Array(Vec::new()),
        };
        drop(_enter);

        Ok(CallToolResult::text_content(vec![TextContent::from(
            response_json.to_string(),
        )]))
    }
}

fn serialize_response(response: &Structure) -> Result<serde_json::Value, serde_json::Error> {
    match response.fields() {
        [] => Ok(serde_json::Value::Array(Vec::new())),
        [field] => serde_json::to_value(field),
        fields => serde_json::to_value(fields),
    }
}

tool_box!(DBusTools, [DBusMethod]);

impl DBusTools {
    pub fn tools_for_bus(bus: Option<Bus>) -> Vec<Tool> {
        let mut tools = Self::tools();
        for tool in &mut tools {
            match bus {
                Some(bus) => {
                    tool.description = Some(format!("Call a method on the {} D-Bus", bus.name()));
                    if let Some(extra) = tool.input_schema.extra.as_mut() {
                        if let Some(properties) = extra
                            .get_mut("properties")
                            .and_then(serde_json::Value::as_object_mut)
                        {
                            properties.remove("bus");
                        }
                        if let Some(required) = extra
                            .get_mut("required")
                            .and_then(serde_json::Value::as_array_mut)
                        {
                            required.retain(|value| value.as_str() != Some("bus"));
                        }
                    }
                }
                None => {
                    tool.description = Some(
                        "Call a method on the D-Bus selected by the required bus argument \
                         (\"session\" or \"system\")"
                            .to_string(),
                    );
                    if let Some(extra) = tool.input_schema.extra.as_mut() {
                        if let Some(properties) = extra
                            .get_mut("properties")
                            .and_then(serde_json::Value::as_object_mut)
                            && let Some(bus) = properties
                                .get_mut("bus")
                                .and_then(serde_json::Value::as_object_mut)
                        {
                            bus.remove("nullable");
                            bus.insert(
                                "type".to_string(),
                                serde_json::Value::String("string".to_string()),
                            );
                        }
                        let required = extra
                            .entry("required".to_string())
                            .or_insert_with(|| serde_json::Value::Array(Vec::new()));
                        if let Some(required) = required.as_array_mut()
                            && !required.iter().any(|value| value.as_str() == Some("bus"))
                        {
                            required.push(serde_json::Value::String("bus".to_string()));
                        }
                    }
                }
            }
        }
        tools
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use zbus::wire::StructureBuilder;

    fn schema_properties(tool: &Tool) -> &serde_json::Map<String, serde_json::Value> {
        tool.input_schema
            .extra
            .as_ref()
            .unwrap()
            .get("properties")
            .unwrap()
            .as_object()
            .unwrap()
    }

    fn schema_required(tool: &Tool) -> &Vec<serde_json::Value> {
        tool.input_schema
            .extra
            .as_ref()
            .unwrap()
            .get("required")
            .unwrap()
            .as_array()
            .unwrap()
    }

    #[test]
    fn test_serialize_response_single_field() {
        let response = StructureBuilder::new().add_field("hello").build().unwrap();
        let value = serialize_response(&response).unwrap();
        assert_eq!(
            value,
            serde_json::json!({"signature": "s", "value": "hello"})
        );
    }

    #[test]
    fn test_serialize_response_multiple_fields() {
        let response = StructureBuilder::new()
            .add_field("hello")
            .add_field(42i32)
            .build()
            .unwrap();
        let value = serialize_response(&response).unwrap();
        assert_eq!(
            value,
            serde_json::json!([
                {"signature": "s", "value": "hello"},
                {"signature": "i", "value": 42}
            ])
        );
    }

    #[test]
    fn test_bus_accepts_session_and_system() {
        assert_eq!(Bus::from_name("session"), Ok(Bus::Session));
        assert_eq!(Bus::from_name("system"), Ok(Bus::System));
    }

    #[test]
    fn test_bus_rejects_unknown_value() {
        assert!(Bus::from_name("bogus").is_err());
    }

    #[test]
    fn test_resolve_bus_without_server_lock() {
        assert!(resolve_bus(None, None).is_err());
        assert_eq!(resolve_bus(None, Some("session")), Ok(Bus::Session));
        assert_eq!(resolve_bus(None, Some("system")), Ok(Bus::System));
    }

    #[test]
    fn test_resolve_bus_uses_locked_bus() {
        assert_eq!(resolve_bus(Some(Bus::Session), None), Ok(Bus::Session));
        assert_eq!(resolve_bus(Some(Bus::System), None), Ok(Bus::System));
        assert_eq!(
            resolve_bus(Some(Bus::Session), Some("session")),
            Ok(Bus::Session)
        );
        assert_eq!(
            resolve_bus(Some(Bus::System), Some("system")),
            Ok(Bus::System)
        );
    }

    #[test]
    fn test_resolve_bus_rejects_mismatch_when_locked() {
        assert!(resolve_bus(Some(Bus::Session), Some("system")).is_err());
        assert!(resolve_bus(Some(Bus::System), Some("session")).is_err());
    }

    #[test]
    fn test_tools_for_bus_requires_bus_when_unlocked() {
        let tools = DBusTools::tools_for_bus(None);
        let tool = &tools[0];
        let properties = schema_properties(tool);
        let required = schema_required(tool);
        assert!(
            properties.contains_key("bus"),
            "unlocked schema should include the bus property"
        );
        assert!(
            required.iter().any(|value| value.as_str() == Some("bus")),
            "unlocked schema should require the bus argument"
        );
        assert!(
            tool.description
                .as_deref()
                .unwrap()
                .contains("required bus argument")
        );
        assert!(
            !properties
                .get("bus")
                .unwrap()
                .as_object()
                .unwrap()
                .contains_key("nullable")
        );
        assert_eq!(
            properties.get("bus").unwrap().get("type").unwrap().as_str(),
            Some("string")
        );
    }

    #[test]
    fn test_tools_for_bus_hides_bus_when_locked() {
        for bus in [Bus::Session, Bus::System] {
            let tools = DBusTools::tools_for_bus(Some(bus));
            let tool = &tools[0];
            let properties = schema_properties(tool);
            let required = schema_required(tool);
            assert!(!properties.contains_key("bus"));
            assert!(!required.iter().any(|value| value.as_str() == Some("bus")));
            let expected = format!("Call a method on the {} D-Bus", bus.name());
            assert_eq!(tool.description.as_deref(), Some(expected.as_str()));
        }
    }
}
