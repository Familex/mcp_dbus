use regex::Regex;
use rust_mcp_sdk::{
    macros::{JsonSchema, mcp_tool},
    schema::{CallToolResult, TextContent, Tool, schema_utils::CallToolError},
    tool_box,
};
use serde_json::{Value, json};
use zbus::message::Body;
use zbus::{Connection, Signature, Structure};

use crate::Bus;
use crate::args::{
    build_body, input_signatures_from_xml, list_methods_from_xml, parse_method_signature,
};

const MAX_BATCH_CALLS: usize = 100;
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

#[mcp_tool(
    name = "call_dbus_method_batch",
    description = "Call the same D-Bus method sequentially with different arguments",
    title = "Call D-Bus Method Batch"
)]
#[derive(Debug, serde::Deserialize, serde::Serialize, JsonSchema)]
pub struct CallMethodBatch {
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
    /// When omitted, the server introspects the object once and uses the
    /// discovered signature for every call in the batch.
    signature: Option<String>,
    /// One entry per invocation; each entry is that invocation's argument list.
    ///
    /// Arguments follow the same JSON and type-inference rules as
    /// `call_dbus_method`. A call with no arguments is `[]`. Batches are limited
    /// to 100 calls.
    calls: Vec<Vec<Value>>,
    /// Error policy for the batch: `"stop"` (the default) stops at the first
    /// failed call, while `"continue"` runs every call and reports each result.
    on_error: Option<String>,
}

#[mcp_tool(
    name = "list_dbus_methods",
    description = "List available D-Bus methods on an object",
    title = "List D-Bus Methods"
)]
#[derive(Debug, serde::Deserialize, serde::Serialize, JsonSchema)]
pub struct ListMethods {
    /// The D-Bus service name.
    service: String,
    /// The D-Bus object path.
    object_path: String,
    /// The D-Bus bus to use: "session" or "system".
    bus: Option<String>,
    /// Optional interface name to limit the result to one interface.
    interface: Option<String>,
}

#[mcp_tool(
    name = "list_dbus_services",
    description = "List available D-Bus services (names starting with colon are excluded)",
    title = "List D-Bus Services"
)]
#[derive(Debug, serde::Deserialize, serde::Serialize, JsonSchema)]
pub struct ListServices {
    /// The D-Bus bus to use: "session" or "system".
    bus: Option<String>,
    /// Optional regular expression used to filter service names.
    ///
    /// Uses Rust regex syntax and is matched against service names, for example
    /// `^org\.gnome\.`.
    filter: Option<String>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum BatchErrorPolicy {
    Stop,
    Continue,
}

impl BatchErrorPolicy {
    fn from_arg(value: Option<&str>) -> Result<Self, String> {
        match value.unwrap_or("stop") {
            "stop" => Ok(Self::Stop),
            "continue" => Ok(Self::Continue),
            other => Err(format!(
                "Unsupported `on_error` value {other:?}: expected `stop` (default) or `continue`."
            )),
        }
    }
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

fn filter_services(names: Vec<String>, filter: Option<&str>) -> Result<Vec<String>, String> {
    let regex = match filter {
        Some(pattern) => Some(Regex::new(pattern).map_err(|e| {
            format!(
                "Invalid regular expression filter {pattern:?}: {e}. The filter uses Rust regex \
                 syntax and is matched against service names."
            )
        })?),
        None => None,
    };

    let mut services = names
        .into_iter()
        .filter(|name| !name.starts_with(':'))
        .filter(|name| regex.as_ref().is_none_or(|regex| regex.is_match(name)))
        .collect::<Vec<_>>();
    services.sort();
    services.dedup();
    Ok(services)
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

async fn fetch_service_names(connection: &Connection) -> Result<Vec<String>, String> {
    let reply = connection
        .call_method(
            Some("org.freedesktop.DBus"),
            "/org/freedesktop/DBus",
            Some("org.freedesktop.DBus"),
            "ListNames",
            &(),
        )
        .await
        .map_err(|e| {
            format!("Failed to list D-Bus services via org.freedesktop.DBus.ListNames: {e}")
        })?;
    let body = reply.body();
    body.deserialize::<Vec<String>>().map_err(|e| {
        format!("org.freedesktop.DBus.ListNames returned a reply that could not be decoded: {e}")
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

impl CallMethodBatch {
    #[tracing::instrument(skip(self))]
    pub async fn call_tool(
        &self,
        server_bus: Option<Bus>,
    ) -> Result<CallToolResult, CallToolError> {
        let policy = BatchErrorPolicy::from_arg(self.on_error.as_deref()).map_err(tool_error)?;
        if self.calls.is_empty() {
            return Err(tool_error(
                "Batch `calls` is empty. Provide at least one argument list, where each list \
                 contains the arguments for one invocation."
                    .to_string(),
            ));
        }
        if self.calls.len() > MAX_BATCH_CALLS {
            return Err(tool_error(format!(
                "Batch contains {} calls, but the maximum supported is {MAX_BATCH_CALLS}. Split \
                 the batch into smaller chunks.",
                self.calls.len()
            )));
        }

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

        let mut results = Vec::with_capacity(self.calls.len());
        let mut stopped_early = false;
        for (index, args) in self.calls.iter().enumerate() {
            match call_one(
                &connection,
                &self.service,
                &self.object_path,
                &self.interface,
                &self.method,
                &signatures,
                args,
            )
            .await
            {
                Ok(value) => results.push(json!({
                    "index": index,
                    "status": "ok",
                    "value": value,
                })),
                Err(err) => {
                    tracing::error!(error = %err, index, method = %self.method, "D-Bus batch call failed");
                    results.push(json!({
                        "index": index,
                        "status": "error",
                        "error": err,
                    }));
                    if policy == BatchErrorPolicy::Stop && index + 1 < self.calls.len() {
                        stopped_early = true;
                        break;
                    }
                }
            }
        }

        let response = json!({
            "results": results,
            "stopped_early": stopped_early,
        });
        Ok(CallToolResult::text_content(vec![TextContent::from(
            response.to_string(),
        )]))
    }
}

impl ListMethods {
    #[tracing::instrument(skip(self))]
    pub async fn call_tool(
        &self,
        server_bus: Option<Bus>,
    ) -> Result<CallToolResult, CallToolError> {
        let (connection, _bus) = connect_bus(server_bus, self.bus.as_deref())
            .await
            .map_err(tool_error)?;
        let xml = fetch_introspection(&connection, &self.service, &self.object_path)
            .await
            .map_err(tool_error)?;
        let interfaces =
            list_methods_from_xml(&xml, self.interface.as_deref()).map_err(tool_error)?;
        let response = json!({
            "service": self.service,
            "object_path": self.object_path,
            "interfaces": interfaces,
        });
        Ok(CallToolResult::text_content(vec![TextContent::from(
            response.to_string(),
        )]))
    }
}

impl ListServices {
    #[tracing::instrument(skip(self))]
    pub async fn call_tool(
        &self,
        server_bus: Option<Bus>,
    ) -> Result<CallToolResult, CallToolError> {
        let (connection, bus) = connect_bus(server_bus, self.bus.as_deref())
            .await
            .map_err(tool_error)?;
        let names = fetch_service_names(&connection).await.map_err(tool_error)?;
        let services = filter_services(names, self.filter.as_deref()).map_err(tool_error)?;
        let response = json!({
            "bus": bus.name(),
            "services": services,
        });
        Ok(CallToolResult::text_content(vec![TextContent::from(
            response.to_string(),
        )]))
    }
}

tool_box!(
    DBusTools,
    [CallMethod, CallMethodBatch, ListMethods, ListServices]
);

fn tool_description(tool_name: &str, bus: Option<Bus>) -> String {
    match (tool_name, bus) {
        ("call_dbus_method", Some(bus)) => format!("Call a method on the {} D-Bus", bus.name()),
        ("call_dbus_method", None) => {
            "Call a method on the D-Bus selected by the required bus argument (\"session\" or \
             \"system\")"
                .to_string()
        }
        ("call_dbus_method_batch", Some(bus)) => format!(
            "Call the same method sequentially on the {} D-Bus with different arguments",
            bus.name()
        ),
        ("call_dbus_method_batch", None) => {
            "Call the same method sequentially on the D-Bus selected by the required bus argument \
             (\"session\" or \"system\") with different arguments"
                .to_string()
        }
        ("list_dbus_methods", Some(bus)) => format!(
            "List methods available on an object on the {} D-Bus, including their input and \
             output signatures",
            bus.name()
        ),
        ("list_dbus_methods", None) => {
            "List methods available on an object on the D-Bus selected by the required bus \
             argument (\"session\" or \"system\"), including their input and output signatures"
                .to_string()
        }
        ("list_dbus_services", Some(bus)) => {
            format!(
                "List available services on the {} D-Bus (names starting with colon are excluded)",
                bus.name()
            )
        }
        ("list_dbus_services", None) => {
            "List available services on the D-Bus selected by the required bus argument \
             (\"session\" or \"system\"); names starting with colon are excluded"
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

    fn schema_required(tool: &Tool) -> &[Value] {
        tool.input_schema
            .extra
            .as_ref()
            .and_then(|extra| extra.get("required"))
            .and_then(Value::as_array)
            .map(Vec::as_slice)
            .unwrap_or(&[])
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
    fn test_batch_error_policy() {
        assert_eq!(
            BatchErrorPolicy::from_arg(None).unwrap(),
            BatchErrorPolicy::Stop
        );
        assert_eq!(
            BatchErrorPolicy::from_arg(Some("continue")).unwrap(),
            BatchErrorPolicy::Continue
        );
        assert!(BatchErrorPolicy::from_arg(Some("bogus")).is_err());
    }

    #[test]
    fn test_filter_services() {
        let names = vec![
            ":1.5".to_string(),
            "org.gnome.dspy".to_string(),
            "org.freedesktop.DBus".to_string(),
            "io.example.App".to_string(),
        ];

        let all = filter_services(names.clone(), None).unwrap();
        assert_eq!(
            all,
            vec![
                "io.example.App".to_string(),
                "org.freedesktop.DBus".to_string(),
                "org.gnome.dspy".to_string(),
            ]
        );

        let filtered = filter_services(names.clone(), Some(r"^org\.gnome\.")).unwrap();
        assert_eq!(filtered, vec!["org.gnome.dspy".to_string()]);

        let err = filter_services(names, Some("[")).unwrap_err();
        assert!(err.contains("Invalid regular expression"), "{err}");
    }

    #[test]
    fn test_tools_for_bus_requires_bus_when_unlocked() {
        let tools = DBusTools::tools_for_bus(None);
        for name in [
            "call_dbus_method",
            "call_dbus_method_batch",
            "list_dbus_methods",
            "list_dbus_services",
        ] {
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
    }

    #[test]
    fn test_tools_for_bus_hides_bus_when_locked() {
        for bus in [Bus::Session, Bus::System] {
            let tools = DBusTools::tools_for_bus(Some(bus));
            for name in [
                "call_dbus_method",
                "call_dbus_method_batch",
                "list_dbus_methods",
                "list_dbus_services",
            ] {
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
}
