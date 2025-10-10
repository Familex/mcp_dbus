use rmcp::ErrorData;
use rmcp::handler::server::{ServerHandler, wrapper::Parameters};
use rmcp::model::{CallToolResult, Content, Implementation, ServerCapabilities, ServerInfo};
use rmcp::{handler::server::router::tool::ToolRouter, tool, tool_handler, tool_router};
use schemars::JsonSchema;
use serde;
use std::collections::HashMap;
use std::hash::Hash;
use std::str::FromStr;
use zbus;
use zbus::connection::Connection;
use zvariant::{ObjectPath, Signature, Structure, StructureBuilder, Value};

#[derive(Clone, serde::Deserialize, JsonSchema)]
pub struct CallMethodRequest {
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

#[derive(Debug, Clone)]
pub struct DBusClient {
    tool_router: ToolRouter<Self>,
}

#[tool_router]
impl DBusClient {
    pub fn new() -> Self {
        Self {
            tool_router: Self::tool_router(),
        }
    }

    #[tool(description = "Call a D-Bus method.")]
    pub async fn call_method(
        &self,
        params: Parameters<CallMethodRequest>,
    ) -> Result<CallToolResult, ErrorData> {
        let request = params.0;

        // Open a connection.
        let connection = Connection::system().await.map_err(|e| {
            tracing::error!(error = e.to_string(), "Failed to connect to D-Bus");
            ErrorData::internal_error(
                "Failed to connect to D-Bus",
                Some(serde_json::Value::String(e.to_string())),
            )
        })?;

        // Parse the body from the arguments.
        let span = tracing::span!(tracing::Level::TRACE, "build_body");
        let _enter = span.enter();
        let body_args = request
            .args
            .iter()
            .map(|a| a.as_str())
            .collect::<Vec<&str>>();
        let body = if body_args.is_empty() {
            None
        } else {
            Some(build_body(body_args)?)
        };
        drop(_enter);

        let result = if let Some(ref body) = body {
            let span = tracing::span!(tracing::Level::TRACE, "call_method_with_body");
            let _enter = span.enter();
            let result = connection
                .call_method(
                    Some(request.service.as_str()),
                    request.object_path.as_str(),
                    Some(request.interface.as_str()),
                    request.method.as_str(),
                    body,
                )
                .await
                .map_err(|e| {
                    tracing::error!(error = e.to_string(), "Failed to call method");
                    ErrorData::internal_error(
                        "Failed to call method",
                        Some(serde_json::Value::String(e.to_string())),
                    )
                })?;
            drop(_enter);
            result
        } else {
            let span = tracing::span!(tracing::Level::TRACE, "call_method_without_body");
            let _enter = span.enter();
            let result = connection
                .call_method(
                    Some(request.service.as_str()),
                    request.object_path.as_str(),
                    Some(request.interface.as_str()),
                    request.method.as_str(),
                    &(),
                )
                .await
                .map_err(|e| {
                    tracing::error!(error = e.to_string(), "Failed to call method");
                    ErrorData::internal_error(
                        "Failed to call method",
                        Some(serde_json::Value::String(e.to_string())),
                    )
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
            ErrorData::internal_error(
                "Failed to deserialize response",
                Some(serde_json::Value::String(e.to_string())),
            )
        })?;
        drop(_enter);

        // Convert the response to a JSON object.
        let span = tracing::span!(tracing::Level::TRACE, "convert_response_to_json");
        let _enter = span.enter();
        let response_json = serde_json::to_value(&response.fields()[0]).map_err(|e| {
            tracing::error!(error = e.to_string(), "Failed to convert response to JSON");
            ErrorData::internal_error(
                "Failed to convert response to JSON",
                Some(serde_json::Value::String(e.to_string())),
            )
        })?;
        drop(_enter);

        Ok(CallToolResult::success(vec![Content::text(
            response_json.to_string(),
        )]))
    }
}

#[tool_handler]
impl ServerHandler for DBusClient {
    fn get_info(&self) -> ServerInfo {
        ServerInfo {
            server_info: Implementation::from_build_env(),
            instructions: Some("Use this tool to call methods on D-Bus services. For example, invoke a method like 'GetProperty' or 'CallWithArgs' on a specified service. Ensure the service name, object path, interface, and method name are provided, and include any required arguments in the call.".into()),
            capabilities: ServerCapabilities::builder().enable_tools().build(),
            ..Default::default()
        }
    }
}

// Parse a string to a value of type T.
fn from_str<T>(v: &str) -> Result<T, ErrorData>
where
    T: FromStr,
    <T as FromStr>::Err: std::fmt::Display,
{
    T::from_str(v).map_err(|e| {
        ErrorData::internal_error(
            "Failed to parse string to value",
            Some(serde_json::Value::String(e.to_string())),
        )
    })
}

// Build a dictionary from a list of key-value pairs.
fn build_dict<K, V>(pairs: Vec<&str>) -> Result<HashMap<K, V>, ErrorData>
where
    K: FromStr + Eq + Hash,
    V: FromStr,
    <K as FromStr>::Err: std::fmt::Display,
    <V as FromStr>::Err: std::fmt::Display,
{
    let mut dict = HashMap::new();
    for chunk in pairs.chunks(2) {
        let k = from_str::<K>(chunk[0]).map_err(|e| {
            ErrorData::internal_error(
                "Failed to parse string to key",
                Some(serde_json::Value::String(e.to_string())),
            )
        })?;
        let v = from_str::<V>(&chunk[1]).map_err(|e| {
            ErrorData::internal_error(
                "Failed to parse string to value",
                Some(serde_json::Value::String(e.to_string())),
            )
        })?;
        dict.insert(k, v);
    }
    Ok(dict)
}

// Build a variant value from type and value strings.
fn build_variant(type_name: &str, value: &str) -> Result<Value<'static>, ErrorData> {
    match type_name {
        "int32" => Ok(Value::I32(from_str::<i32>(value)?)),
        "uint32" => Ok(Value::U32(from_str::<u32>(value)?)),
        "int64" => Ok(Value::I64(from_str::<i64>(value)?)),
        "uint64" => Ok(Value::U64(from_str::<u64>(value)?)),
        "int16" => Ok(Value::I16(from_str::<i16>(value)?)),
        "uint16" => Ok(Value::U16(from_str::<u16>(value)?)),
        "byte" => Ok(Value::U8(from_str::<u8>(value)?)),
        "double" => Ok(Value::F64(from_str::<f64>(value)?)),
        "boolean" | "bool" => Ok(Value::Bool(from_str::<bool>(value)?)),
        "string" => Ok(Value::Str(value.to_string().into())),
        "signature" => {
            let sig = Signature::try_from(value).map_err(|e| {
                ErrorData::internal_error(
                    "Invalid signature",
                    Some(serde_json::Value::String(e.to_string())),
                )
            })?;
            Ok(Value::Signature(sig))
        }
        "objpath" => {
            let obj_path = ObjectPath::try_from(value.to_string()).map_err(|e| {
                ErrorData::internal_error(
                    "Invalid object path",
                    Some(serde_json::Value::String(e.to_string())),
                )
            })?;
            Ok(Value::ObjectPath(obj_path))
        }
        _ => Err(ErrorData::internal_error(
            format!("Unsupported variant type: {}", type_name),
            None,
        )),
    }
}

// Build a message body, parsing values from the arguments. Arguments encode the
// type of the value into the string itself in the format "type:value". All
// basic types are supported, as well as arrays of basic types.
fn build_body(args: Vec<&str>) -> Result<Structure<'static>, ErrorData> {
    let mut builder = StructureBuilder::new();

    for arg in args {
        let (type_name, value) = {
            let splits = arg.splitn(2, ':').collect::<Vec<&str>>();
            (splits[0], splits[1])
        };

        match type_name {
            // Basic types
            "int32" => {
                builder = builder.add_field(from_str::<i32>(value)?);
            }
            "uint32" => {
                builder = builder.add_field(from_str::<u32>(value)?);
            }
            "int64" => {
                builder = builder.add_field(from_str::<i64>(value)?);
            }
            "uint64" => {
                builder = builder.add_field(from_str::<u64>(value)?);
            }
            "int16" => {
                builder = builder.add_field(from_str::<i16>(value)?);
            }
            "uint16" => {
                builder = builder.add_field(from_str::<u16>(value)?);
            }
            "byte" => {
                builder = builder.add_field(from_str::<u8>(value)?);
            }
            "double" => {
                builder = builder.add_field(from_str::<f64>(value)?);
            }
            "boolean" | "bool" => {
                builder = builder.add_field(from_str::<bool>(value)?);
            }
            "signature" => {
                builder = builder.add_field(Signature::try_from(value).map_err(|e| {
                    ErrorData::internal_error(
                        "Invalid signature",
                        Some(serde_json::Value::String(e.to_string())),
                    )
                })?)
            }
            "objpath" => {
                builder =
                    builder.add_field(ObjectPath::try_from(value.to_string()).map_err(|e| {
                        ErrorData::internal_error(
                            "Invalid object path",
                            Some(serde_json::Value::String(e.to_string())),
                        )
                    })?)
            }
            "string" => {
                builder = builder.add_field(value.to_string());
            }
            "variant" => {
                let (variant_type, variant_value) = {
                    let splits = value.splitn(2, ':').collect::<Vec<&str>>();
                    if splits.len() != 2 {
                        return Err(ErrorData::internal_error(
                            format!(
                                "Invalid variant format '{}': expected format: variant:<type>:<value>",
                                value
                            ),
                            None,
                        ));
                    }
                    (splits[0], splits[1])
                };

                let variant_value = build_variant(variant_type, variant_value)?;
                builder = builder.add_field(variant_value);
            }
            "array" => {
                let (element_type, values) = {
                    let splits = value.splitn(2, ':').collect::<Vec<&str>>();
                    if splits.len() != 2 {
                        return Err(ErrorData::internal_error(
                            format!(
                                "Invalid array type '{}': expected format: array:<element_type>:<comma_separated_values>",
                                value
                            ),
                            None,
                        ));
                    }
                    (splits[0], splits[1].split(',').collect::<Vec<&str>>())
                };

                match element_type {
                    "int32" => {
                        let array: Result<Vec<i32>, ErrorData> =
                            values.iter().map(|v| from_str::<i32>(v.trim())).collect();
                        builder = builder.add_field(array?);
                    }
                    "uint32" => {
                        let array: Result<Vec<u32>, ErrorData> =
                            values.iter().map(|v| from_str::<u32>(v.trim())).collect();
                        builder = builder.add_field(array?);
                    }
                    "int64" => {
                        let array: Result<Vec<i64>, ErrorData> =
                            values.iter().map(|v| from_str::<i64>(v.trim())).collect();
                        builder = builder.add_field(array?);
                    }
                    "uint64" => {
                        let array: Result<Vec<u64>, ErrorData> =
                            values.iter().map(|v| from_str::<u64>(v.trim())).collect();
                        builder = builder.add_field(array?);
                    }
                    "int16" => {
                        let array: Result<Vec<i16>, ErrorData> =
                            values.iter().map(|v| from_str::<i16>(v.trim())).collect();
                        builder = builder.add_field(array?);
                    }
                    "uint16" => {
                        let array: Result<Vec<u16>, ErrorData> =
                            values.iter().map(|v| from_str::<u16>(v.trim())).collect();
                        builder = builder.add_field(array?);
                    }
                    "byte" => {
                        let array: Result<Vec<u8>, ErrorData> =
                            values.iter().map(|v| from_str::<u8>(v.trim())).collect();
                        builder = builder.add_field(array?);
                    }
                    "double" => {
                        let array: Result<Vec<f64>, ErrorData> =
                            values.iter().map(|v| from_str::<f64>(v.trim())).collect();
                        builder = builder.add_field(array?);
                    }
                    "boolean" | "bool" => {
                        let array: Result<Vec<bool>, ErrorData> =
                            values.iter().map(|v| from_str::<bool>(v.trim())).collect();
                        builder = builder.add_field(array?);
                    }
                    "string" => {
                        let array: Vec<String> =
                            values.iter().map(|v| v.trim().to_string()).collect();
                        builder = builder.add_field(array);
                    }
                    "objpath" => {
                        let array: Result<Vec<ObjectPath>, ErrorData> = values
                            .iter()
                            .map(|v| {
                                ObjectPath::try_from(v.trim().to_string()).map_err(|e| {
                                    ErrorData::internal_error(
                                        format!("Invalid object path array value: {}", e),
                                        None,
                                    )
                                })
                            })
                            .collect();
                        builder = builder.add_field(array.map_err(|e| {
                            ErrorData::internal_error(
                                format!("Invalid object path array value: {}", e),
                                None,
                            )
                        })?);
                    }
                    "signature" => {
                        let array: Result<Vec<Signature>, ErrorData> = values
                            .iter()
                            .map(|v| from_str::<Signature>(v.trim()))
                            .collect();
                        builder = builder.add_field(array?);
                    }
                    "variant" => {
                        let array: Result<Vec<Value<'static>>, ErrorData> = values
                            .iter()
                            .map(|v| {
                                let (variant_type, variant_value) = {
                                    let splits = v.splitn(2, ':').collect::<Vec<&str>>();
                                    (splits[0], splits[1])
                                };
                                let variant_value = build_variant(variant_type, variant_value)?;
                                Ok(variant_value)
                            })
                            .collect();
                        builder = builder.add_field(array?);
                    }
                    _ => {
                        return Err(ErrorData::internal_error(
                            format!("Unsupported array element type: {}", element_type),
                            None,
                        ));
                    }
                }
            }
            "dict" => {
                let (key_type, value_type, pairs) = {
                    let splits = value.splitn(3, ':').collect::<Vec<&str>>();
                    if splits.len() != 3 {
                        return Err(ErrorData::internal_error(
                            format!(
                                "Invalid dictionary type '{}': expected format: dict:<key_type>:<value_type>:<comma_separated_pairs>",
                                value
                            ),
                            None,
                        ));
                    }
                    (
                        splits[0],
                        splits[1],
                        splits[2]
                            .trim_matches('"')
                            .split(',')
                            .collect::<Vec<&str>>(),
                    )
                };

                // Length of pairs should be even; an odd number of pairs
                // indicates a malformed dictionary.
                if pairs.len() % 2 != 0 {
                    return Err(ErrorData::internal_error(
                        format!(
                            "Invalid dictionary type '{}': expected even number of pairs",
                            value
                        ),
                        None,
                    ));
                }

                // Build the dictionary based on key and value types
                match (key_type, value_type) {
                    ("string", "int32") => {
                        builder = builder.add_field(build_dict::<String, i32>(pairs)?);
                    }
                    ("string", "uint32") => {
                        builder = builder.add_field(build_dict::<String, u32>(pairs)?);
                    }
                    ("string", "int64") => {
                        builder = builder.add_field(build_dict::<String, i64>(pairs)?);
                    }
                    ("string", "uint64") => {
                        builder = builder.add_field(build_dict::<String, u64>(pairs)?);
                    }
                    ("string", "int16") => {
                        builder = builder.add_field(build_dict::<String, i16>(pairs)?);
                    }
                    ("string", "uint16") => {
                        builder = builder.add_field(build_dict::<String, u16>(pairs)?);
                    }
                    ("string", "byte") => {
                        builder = builder.add_field(build_dict::<String, u8>(pairs)?);
                    }
                    ("string", "double") => {
                        builder = builder.add_field(build_dict::<String, f64>(pairs)?);
                    }
                    ("string", "boolean") | ("string", "bool") => {
                        builder = builder.add_field(build_dict::<String, bool>(pairs)?);
                    }
                    ("string", "string") => {
                        builder = builder.add_field(build_dict::<String, String>(pairs)?);
                    }
                    ("string", "variant") => {
                        let mut dict: HashMap<String, Value<'static>> = HashMap::new();
                        for chunk in pairs.chunks(2) {
                            let (key, variant_type, variant_value) = {
                                let (variant_type, variant_value) = {
                                    let splits = chunk[1].splitn(2, ':').collect::<Vec<&str>>();
                                    (splits[0], splits[1])
                                };
                                (
                                    chunk[0].trim_matches('"'),
                                    variant_type.trim_matches('"'),
                                    variant_value.trim_matches('"'),
                                )
                            };
                            let encoded_variant = build_variant(variant_type, variant_value)?;
                            dict.insert(key.to_string(), encoded_variant);
                        }

                        builder = builder.add_field(dict);
                    }
                    _ => {
                        return Err(ErrorData::internal_error(
                            format!(
                                "Unsupported dictionary key-value type combination: {}:{}",
                                key_type, value_type
                            ),
                            None,
                        ));
                    }
                }
            }
            _ => {
                return Err(ErrorData::internal_error(
                    format!("Unsupported type: {}", type_name),
                    None,
                ));
            }
        };
    }

    Ok(builder.build().map_err(|e| {
        ErrorData::internal_error(
            "Failed to build message body",
            Some(serde_json::Value::String(e.to_string())),
        )
    })?)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_int32() {
        let args = vec!["int32:42"];
        let result = build_body(args);
        assert!(result.is_ok(), "Int32 parsing should succeed: {:?}", result);
        let body = result.unwrap();
        assert_eq!(body.fields()[0], Value::I32(42));
    }

    #[test]
    fn test_uint32() {
        let args = vec!["uint32:42"];
        let result = build_body(args);
        assert!(
            result.is_ok(),
            "Uint32 parsing should succeed: {:?}",
            result
        );
        let body = result.unwrap();
        assert_eq!(body.fields()[0], Value::U32(42));
    }

    #[test]
    fn test_int64() {
        let args = vec!["int64:42"];
        let result = build_body(args);
        assert!(result.is_ok(), "Int64 parsing should succeed: {:?}", result);
        let body = result.unwrap();
        assert_eq!(body.fields()[0], Value::I64(42));
    }

    #[test]
    fn test_uint64() {
        let args = vec!["uint64:42"];
        let result = build_body(args);
        assert!(
            result.is_ok(),
            "Uint64 parsing should succeed: {:?}",
            result
        );
        let body = result.unwrap();
        assert_eq!(body.fields()[0], Value::U64(42));
    }

    #[test]
    fn test_int16() {
        let args = vec!["int16:42"];
        let result = build_body(args);
        assert!(result.is_ok(), "Int16 parsing should succeed: {:?}", result);
        let body = result.unwrap();
        assert_eq!(body.fields()[0], Value::I16(42));
    }

    #[test]
    fn test_uint16() {
        let args = vec!["uint16:42"];
        let result = build_body(args);
        assert!(
            result.is_ok(),
            "Uint16 parsing should succeed: {:?}",
            result
        );
        let body = result.unwrap();
        assert_eq!(body.fields()[0], Value::U16(42));
    }

    #[test]
    fn test_byte() {
        let args = vec!["byte:42"];
        let result = build_body(args);
        assert!(result.is_ok(), "Byte parsing should succeed: {:?}", result);
        let body = result.unwrap();
        assert_eq!(body.fields()[0], Value::U8(42));
    }

    #[test]
    fn test_double() {
        let args = vec!["double:42.0"];
        let result = build_body(args);
        assert!(
            result.is_ok(),
            "Double parsing should succeed: {:?}",
            result
        );
        let body = result.unwrap();
        assert_eq!(body.fields()[0], Value::F64(42.0));
    }

    #[test]
    fn test_boolean() {
        let args = vec!["boolean:true"];
        let result = build_body(args);
        assert!(
            result.is_ok(),
            "Boolean parsing should succeed: {:?}",
            result
        );
        let body = result.unwrap();
        assert_eq!(body.fields()[0], Value::Bool(true));
    }

    #[test]
    fn test_signature() {
        let args = vec!["signature:s"];
        let result = build_body(args);
        assert!(
            result.is_ok(),
            "Signature parsing should succeed: {:?}",
            result
        );
        let body = result.unwrap();
        assert_eq!(
            body.fields()[0],
            Value::Signature(Signature::try_from("s").unwrap())
        );
    }

    #[test]
    fn test_object_path() {
        let args = vec!["objpath:/org/freedesktop/systemd1"];
        let result = build_body(args);
        assert!(
            result.is_ok(),
            "Object path parsing should succeed: {:?}",
            result
        );
        let body = result.unwrap();
        assert_eq!(
            body.fields()[0],
            Value::ObjectPath(ObjectPath::try_from("/org/freedesktop/systemd1").unwrap())
        );
    }

    #[test]
    fn test_string() {
        let args = vec!["string:hello"];
        let result = build_body(args);
        assert!(
            result.is_ok(),
            "String parsing should succeed: {:?}",
            result
        );
        let body = result.unwrap();
        assert_eq!(body.fields()[0], Value::Str(String::from("hello").into()));
    }

    #[test]
    fn test_string_array() {
        let args = vec!["array:string:hello,world"];
        let result = build_body(args);
        assert!(
            result.is_ok(),
            "String array parsing should succeed: {:?}",
            result
        );
        let body = result.unwrap();
        assert_eq!(
            body.fields()[0],
            Value::Array(zvariant::Array::from(vec!["hello", "world"])),
        );
    }

    #[test]
    fn test_object_path_array() {
        let args = vec!["array:objpath:/org/freedesktop/systemd1,/org/freedesktop/systemd2"];
        let result = build_body(args);
        assert!(
            result.is_ok(),
            "Object path array parsing should succeed: {:?}",
            result
        );
        let body = result.unwrap();
        assert_eq!(
            body.fields()[0],
            Value::Array(zvariant::Array::from(vec![
                ObjectPath::try_from("/org/freedesktop/systemd1").unwrap(),
                ObjectPath::try_from("/org/freedesktop/systemd2").unwrap(),
            ]))
        );
    }

    #[test]
    fn test_signature_array() {
        let args = vec!["array:signature:s,t"];
        let result = build_body(args);
        assert!(
            result.is_ok(),
            "Signature array parsing should succeed: {:?}",
            result
        );
        let body = result.unwrap();
        assert_eq!(
            body.fields()[0],
            Value::Array(zvariant::Array::from(vec![
                Signature::try_from("s").unwrap(),
                Signature::try_from("t").unwrap(),
            ]))
        );
    }

    #[test]
    fn test_variant_array() {
        let args = vec!["array:variant:string:hello,string:world"];
        let result = build_body(args);
        assert!(
            result.is_ok(),
            "Variant array parsing should succeed: {:?}",
            result
        );
        let body = result.unwrap();
        assert_eq!(
            body.fields()[0],
            Value::Array(zvariant::Array::from(vec![
                Value::Str(String::from("hello").into()),
                Value::Str(String::from("world").into()),
            ])),
        );
    }

    #[test]
    fn test_dictionary_string_int32() {
        let args = vec!["dict:string:int32:\"one\",1,\"two\",2,\"three\",3"];
        let result = build_body(args);
        assert!(
            result.is_ok(),
            "Dictionary parsing should succeed: {:?}",
            result
        );
    }

    #[test]
    fn test_dictionary_string_string() {
        let args = vec!["dict:string:string:\"name\",\"John\",\"city\",\"NYC\""];
        let result = build_body(args);
        assert!(
            result.is_ok(),
            "String-string dictionary parsing should succeed: {:?}",
            result
        );
    }

    #[test]
    fn test_dictionary_string_variant() {
        let args = vec!["dict:string:variant:\"name\",\"string:John\",\"zip\",\"int32:10001\""];
        let result = build_body(args);
        assert!(
            result.is_ok(),
            "String-variant dictionary parsing should succeed: {:?}",
            result
        );
    }

    #[test]
    fn test_dictionary_invalid_pairs() {
        let args = vec!["dict:string:int32:\"one\",1,\"two\""];
        let result = build_body(args);
        assert!(
            result.is_err(),
            "Dictionary with odd number of pairs should fail"
        );
    }

    #[test]
    fn test_dictionary_unsupported_types() {
        let args = vec!["dict:float:int32:1.0,1"];
        let result = build_body(args);
        assert!(
            result.is_err(),
            "Dictionary with unsupported key type should fail"
        );
    }

    #[test]
    fn test_variant_string() {
        let args = vec!["variant:string:hello"];
        let result = build_body(args);
        assert!(
            result.is_ok(),
            "Variant string parsing should succeed: {:?}",
            result
        );
    }

    #[test]
    fn test_variant_int32() {
        let args = vec!["variant:int32:42"];
        let result = build_body(args);
        assert!(
            result.is_ok(),
            "Variant int32 parsing should succeed: {:?}",
            result
        );
    }

    #[test]
    fn test_variant_boolean() {
        let args = vec!["variant:bool:true"];
        let result = build_body(args);
        assert!(
            result.is_ok(),
            "Variant boolean parsing should succeed: {:?}",
            result
        );
    }

    #[test]
    fn test_variant_invalid_format() {
        let args = vec!["variant:string"];
        let result = build_body(args);
        assert!(result.is_err(), "Variant with invalid format should fail");
    }

    #[test]
    fn test_variant_unsupported_type() {
        let args = vec!["variant:float:3.14"];
        let result = build_body(args);
        assert!(result.is_err(), "Variant with unsupported type should fail");
    }
}
