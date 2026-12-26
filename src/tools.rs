use rust_mcp_sdk::{
    macros::{JsonSchema, mcp_tool},
    schema::{CallToolResult, TextContent, Tool, schema_utils::CallToolError},
    tool_box,
};
use serde_json::Value;
use zbus::message::Body;
use zbus::{Connection, Signature, Structure};

use crate::Bus;
use crate::args::{build_body, input_signatures_from_xml, parse_method_signature};

const INTROSPECTABLE_INTERFACE: &str = "org.freedesktop.DBus.Introspectable";

#[mcp_tool(
    name = "call_dbus_method",
    description = "Call a method on the session or system D-Bus",
    title = "Call D-Bus Method"
)]
#[derive(Debug, serde::Deserialize, serde::Serialize, JsonSchema)]
pub struct CallMethod {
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
    /// The D-Bus input signature for the method, for example `"ss"`, `"a{sv}"`,
    /// or `"(su)"`.
    ///
    /// When omitted, the server introspects the object to discover the method
    /// signature. Provide it when introspection is unavailable or restricted.
    /// Use an empty string for a method with no arguments.
    signature: Option<String>,
    /// Arguments for the D-Bus method as JSON values.
    ///
    /// The server converts each value to the D-Bus type from the method's
    /// input signature. Type inference handles simple values, arrays,
    /// dictionaries, structs, and nested containers. JSON null is not a D-Bus
    /// value and is rejected.
    ///
    /// A variant (`v`) cannot imply its inner type. Pass such values as a
    /// single-key object whose key is `$` plus a D-Bus signature, for example
    /// `{"$s": "hello"}`, `{"$u": 42}`, or `{"$as": ["a", "b"]}`. The same
    /// wrapper applies to the values of an `a{sv}` dictionary.
    args: Vec<Value>,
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

async fn connect_bus(
    server_bus: Option<Bus>,
    requested: Option<&str>,
) -> Result<(Connection, Bus), String> {
    let bus = resolve_bus(server_bus, requested)?;
    let connection = match bus {
        Bus::Session => Connection::session().await,
        Bus::System => Connection::system().await,
    }
    .map_err(|e| format!("Failed to connect to {} D-Bus: {e}", bus.name()))?;
    Ok((connection, bus))
}

async fn fetch_introspection(
    connection: &Connection,
    service: &str,
    object_path: &str,
) -> Result<String, String> {
    let reply = connection
        .call_method(
            Some(service),
            object_path,
            Some(INTROSPECTABLE_INTERFACE),
            "Introspect",
            &(),
        )
        .await
        .map_err(|e| {
            format!("Could not introspect object {object_path:?} on service {service:?}: {e}")
        })?;
    let body = reply.body();
    body.deserialize::<String>().map_err(|e| {
        format!(
            "Service {service:?} returned an introspection reply for {object_path:?} that could \
             not be decoded as a string: {e}"
        )
    })
}

async fn resolve_input_signatures(
    connection: &Connection,
    service: &str,
    object_path: &str,
    interface: &str,
    method: &str,
    explicit_signature: Option<&str>,
) -> Result<Vec<Signature>, String> {
    if let Some(signature) = explicit_signature {
        return parse_method_signature(signature)
            .map_err(|e| format!("Invalid `signature` argument {signature:?}: {e}"));
    }

    let xml = fetch_introspection(connection, service, object_path)
        .await
        .map_err(|e| {
            format!(
                "{e}. The input signature for {interface}.{method} could not be discovered. \
                 Supply the method's D-Bus input signature in the `signature` field to skip \
                 introspection."
            )
        })?;
    input_signatures_from_xml(&xml, interface, method).map_err(|e| {
        format!(
            "Could not determine the input signature for {interface}.{method} on {object_path} \
             (service {service}): {e} Supply the method's D-Bus input signature in the \
             `signature` field to skip introspection."
        )
    })
}

async fn call_one(
    connection: &Connection,
    service: &str,
    object_path: &str,
    interface: &str,
    method: &str,
    signatures: &[Signature],
    args: &[Value],
) -> Result<Value, String> {
    let body = build_body(args, signatures)
        .map_err(|e| format!("Could not encode arguments for {interface}.{method}: {e}"))?;
    let result = match body.as_ref() {
        Some(body) => {
            connection
                .call_method(Some(service), object_path, Some(interface), method, body)
                .await
        }
        None => {
            connection
                .call_method(Some(service), object_path, Some(interface), method, &())
                .await
        }
    }
    .map_err(|e| {
        format!("D-Bus call {interface}.{method} on {object_path} (service {service}) failed: {e}")
    })?;

    response_to_json(&result.body()).map_err(|e| {
        format!(
            "D-Bus call {interface}.{method} on {object_path} succeeded, but its reply could not \
             be converted to JSON: {e}"
        )
    })
}

fn response_to_json(body: &Body) -> Result<Value, String> {
    if body.is_empty() {
        return Ok(Value::Array(Vec::new()));
    }
    let response = body
        .deserialize::<Structure>()
        .map_err(|e| format!("Invalid D-Bus response body: {e}"))?;
    serialize_response(&response).map_err(|e| format!("Failed to serialize D-Bus response: {e}"))
}

fn serialize_response(response: &Structure) -> Result<Value, serde_json::Error> {
    match response.fields() {
        [] => Ok(Value::Array(Vec::new())),
        [field] => serde_json::to_value(field),
        fields => serde_json::to_value(fields),
    }
}

fn tool_error(message: String) -> CallToolError {
    tracing::error!(error = %message, "D-Bus tool call failed");
    CallToolError::from_message(message)
}

impl CallMethod {
    #[tracing::instrument(skip(self))]
    pub async fn call_tool(
        &self,
        server_bus: Option<Bus>,
    ) -> Result<CallToolResult, CallToolError> {
        let (connection, _bus) = connect_bus(server_bus, self.bus.as_deref())
            .await
            .map_err(tool_error)?;
        let signatures = resolve_input_signatures(
            &connection,
            &self.service,
            &self.object_path,
            &self.interface,
            &self.method,
            self.signature.as_deref(),
        )
        .await
        .map_err(tool_error)?;
        let value = call_one(
            &connection,
            &self.service,
            &self.object_path,
            &self.interface,
            &self.method,
            &signatures,
            &self.args,
        )
        .await
        .map_err(tool_error)?;

        Ok(CallToolResult::text_content(vec![TextContent::from(
            value.to_string(),
        )]))
    }
}

tool_box!(DBusTools, [CallMethod]);

fn tool_description(tool_name: &str, bus: Option<Bus>) -> String {
    match (tool_name, bus) {
        ("call_dbus_method", Some(bus)) => format!("Call a method on the {} D-Bus", bus.name()),
        ("call_dbus_method", None) => {
            "Call a method on the D-Bus selected by the required bus argument (\"session\" or \
             \"system\")"
                .to_string()
        }
        _ => String::new(),
    }
}

impl DBusTools {
    pub fn tools_for_bus(bus: Option<Bus>) -> Vec<Tool> {
        let mut tools = Self::tools();
        for tool in &mut tools {
            tool.description = Some(tool_description(&tool.name, bus));
            match bus {
                Some(_) => {
                    if let Some(extra) = tool.input_schema.extra.as_mut() {
                        if let Some(properties) =
                            extra.get_mut("properties").and_then(Value::as_object_mut)
                        {
                            properties.remove("bus");
                        }
                        if let Some(required) =
                            extra.get_mut("required").and_then(Value::as_array_mut)
                        {
                            required.retain(|value| value.as_str() != Some("bus"));
                        }
                    }
                }
                None => {
                    if let Some(extra) = tool.input_schema.extra.as_mut() {
                        if let Some(properties) =
                            extra.get_mut("properties").and_then(Value::as_object_mut)
                            && let Some(bus) =
                                properties.get_mut("bus").and_then(Value::as_object_mut)
                        {
                            bus.remove("nullable");
                            bus.insert("type".to_string(), Value::String("string".to_string()));
                        }
                        let required = extra
                            .entry("required".to_string())
                            .or_insert_with(|| Value::Array(Vec::new()));
                        if let Some(required) = required.as_array_mut()
                            && !required.iter().any(|value| value.as_str() == Some("bus"))
                        {
                            required.push(Value::String("bus".to_string()));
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

    fn schema_properties(tool: &Tool) -> &serde_json::Map<String, Value> {
        tool.input_schema
            .extra
            .as_ref()
            .unwrap()
            .get("properties")
            .unwrap()
            .as_object()
            .unwrap()
    }

    fn schema_required(tool: &Tool) -> &Vec<Value> {
        tool.input_schema
            .extra
            .as_ref()
            .unwrap()
            .get("required")
            .unwrap()
            .as_array()
            .unwrap()
    }

    fn tool<'a>(tools: &'a [Tool], name: &str) -> &'a Tool {
        tools
            .iter()
            .find(|tool| tool.name == name)
            .unwrap_or_else(|| panic!("tool {name} not found"))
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
        let name = "call_dbus_method";
        let tool = tool(&tools, name);
        let properties = schema_properties(tool);
        let required = schema_required(tool);
        assert!(
            properties.contains_key("bus"),
            "{name} should include the bus property"
        );
        assert!(
            required.iter().any(|value| value.as_str() == Some("bus")),
            "{name} should require the bus argument"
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
            let name = "call_dbus_method";
            let tool = tool(&tools, name);
            let properties = schema_properties(tool);
            let required = schema_required(tool);
            assert!(!properties.contains_key("bus"));
            assert!(!required.iter().any(|value| value.as_str() == Some("bus")));
            let description = tool.description.as_deref().unwrap();
            assert!(
                description.contains(bus.name()),
                "{name} description should name the bus: {description}"
            );
        }
    }
}
