use serde::Serialize;
use serde_json::Value;
use zbus::wire::StructureBuilder;
use zbus::{Array, Dict, ObjectPath, Signature, Structure, Variant};
use zbus_xml::{ArgDirection, Node};

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct InterfaceInfo {
    pub name: String,
    pub methods: Vec<MethodInfo>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct MethodInfo {
    pub name: String,
    pub input_signature: String,
    pub inputs: Vec<ArgInfo>,
    pub output_signature: String,
    pub outputs: Vec<ArgInfo>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct ArgInfo {
    pub name: Option<String>,
    #[serde(rename = "type")]
    pub ty: String,
}

fn method_info(method: &zbus_xml::Method<'_>) -> MethodInfo {
    let mut inputs = Vec::new();
    let mut outputs = Vec::new();
    for arg in method.args() {
        let info = ArgInfo {
            name: arg.name().map(str::to_string),
            ty: arg.ty().to_string(),
        };
        match arg.direction().unwrap_or(ArgDirection::In) {
            ArgDirection::In => inputs.push(info),
            ArgDirection::Out => outputs.push(info),
        }
    }
    MethodInfo {
        name: method.name().to_string(),
        input_signature: inputs.iter().map(|arg| arg.ty.as_str()).collect(),
        inputs,
        output_signature: outputs.iter().map(|arg| arg.ty.as_str()).collect(),
        outputs,
    }
}

/// Summarize the methods of an introspection document.
pub fn list_methods_from_xml(
    xml: &str,
    interface_filter: Option<&str>,
) -> Result<Vec<InterfaceInfo>, String> {
    let node =
        Node::try_from(xml).map_err(|e| format!("Could not parse D-Bus introspection XML: {e}"))?;

    if let Some(interface_name) = interface_filter {
        let interface = node
            .interfaces()
            .iter()
            .find(|interface| interface.name() == interface_name)
            .ok_or_else(|| {
                let available = node
                    .interfaces()
                    .iter()
                    .map(|interface| interface.name().to_string())
                    .collect::<Vec<_>>();
                format!(
                    "Interface `{interface_name}` was not found in the object's introspection \
                     data. Available interfaces: {}.",
                    if available.is_empty() {
                        "(none)".to_string()
                    } else {
                        available.join(", ")
                    }
                )
            })?;
        return Ok(vec![InterfaceInfo {
            name: interface.name().to_string(),
            methods: interface.methods().map(method_info).collect(),
        }]);
    }

    Ok(node
        .interfaces()
        .iter()
        .map(|interface| InterfaceInfo {
            name: interface.name().to_string(),
            methods: interface.methods().map(method_info).collect(),
        })
        .collect())
}

/// Parse a D-Bus input signature into one signature per top-level argument.
pub fn parse_method_signature(signature: &str) -> Result<Vec<Signature>, String> {
    let parsed = Signature::from_message_body_bytes(signature.as_bytes()).map_err(|e| {
        format!(
            "Invalid D-Bus input signature {signature:?}: {e}. Expected D-Bus signature syntax \
             such as `s`, `su`, `a{{sv}}`, or `(su)`."
        )
    })?;

    Ok(match parsed {
        Signature::Unit => Vec::new(),
        Signature::Structure(fields) => fields.iter().cloned().collect(),
        other => vec![other],
    })
}

/// Print a list of argument signatures exactly as they would appear in a D-Bus input signature.
pub fn signature_list(signatures: &[Signature]) -> String {
    signatures.iter().map(ToString::to_string).collect()
}

/// Parse a signature that must describe exactly one complete D-Bus type.
fn parse_single_signature(signature: &str) -> Result<Signature, String> {
    let mut types = parse_method_signature(signature)?;
    match types.len() {
        0 => Err(format!(
            "Invalid D-Bus signature {signature:?}: expected exactly one complete type, got an \
             empty signature."
        )),
        1 => Ok(types.pop().expect("length was checked")),
        count => Err(format!(
            "Invalid D-Bus signature {signature:?}: expected exactly one complete type, but it \
             contains {count} top-level types. Wrap a struct in parentheses, for example `(su)`."
        )),
    }
}

/// Find the input argument signatures for a method in introspection XML.
pub fn input_signatures_from_xml(
    xml: &str,
    interface_name: &str,
    method_name: &str,
) -> Result<Vec<Signature>, String> {
    let node =
        Node::try_from(xml).map_err(|e| format!("Could not parse D-Bus introspection XML: {e}"))?;

    let interface = node
        .interfaces()
        .iter()
        .find(|interface| interface.name() == interface_name)
        .ok_or_else(|| {
            let available = node
                .interfaces()
                .iter()
                .map(|interface| interface.name().to_string())
                .collect::<Vec<_>>();
            format!(
                "Interface `{interface_name}` was not found in the object's introspection data. \
                 Available interfaces: {}.",
                if available.is_empty() {
                    "(none)".to_string()
                } else {
                    available.join(", ")
                }
            )
        })?;

    let method = interface
        .methods()
        .find(|method| method.name() == method_name)
        .ok_or_else(|| {
            let available = interface
                .methods()
                .map(|method| method.name().to_string())
                .collect::<Vec<_>>();
            format!(
                "Method `{method_name}` was not found on interface `{interface_name}`. Methods on \
                 that interface: {}.",
                if available.is_empty() {
                    "(none)".to_string()
                } else {
                    available.join(", ")
                }
            )
        })?;

    Ok(method
        .args()
        .iter()
        .filter(|arg| arg.direction().unwrap_or(ArgDirection::In) == ArgDirection::In)
        .map(|arg| arg.ty().clone())
        .collect())
}

/// Convert JSON arguments into a D-Bus call body using the inferred input signatures.
pub fn build_body(
    args: &[Value],
    signatures: &[Signature],
) -> Result<Option<Structure<'static>>, String> {
    if args.len() != signatures.len() {
        return Err(format!(
            "Argument count mismatch for D-Bus input signature `{}`: expected {} argument(s), got \
             {}.",
            signature_list(signatures),
            signatures.len(),
            args.len()
        ));
    }

    if signatures.is_empty() {
        return Ok(None);
    }

    let mut builder = StructureBuilder::new();
    for (index, (value, signature)) in args.iter().zip(signatures).enumerate() {
        let path = format!("argument {index}");
        builder = builder.append_field(json_to_variant(value, signature, &path)?);
    }

    builder
        .build()
        .map(Some)
        .map_err(|e| format!("Failed to build D-Bus call body: {e}"))
}

fn describe_json(value: &Value) -> String {
    match value {
        Value::Null => "null".to_string(),
        Value::Bool(value) => format!("boolean {value}"),
        Value::Number(value) => format!("number {value}"),
        Value::String(value) => {
            let mut preview = value.chars().take(48).collect::<String>();
            if value.chars().count() > 48 {
                preview.push_str("...");
            }
            format!("string {preview:?}")
        }
        Value::Array(values) => format!("array with {} item(s)", values.len()),
        Value::Object(values) => format!("object with {} key(s)", values.len()),
    }
}

fn json_to_variant(
    value: &Value,
    signature: &Signature,
    path: &str,
) -> Result<Variant<'static>, String> {
    match signature {
        Signature::U8 => {
            Ok(Variant::U8(
                integer_from_json(value, path, 'y', "BYTE", 0, u8::MAX.into())? as u8,
            ))
        }
        Signature::Bool => Ok(Variant::Bool(bool_from_json(value, path)?)),
        Signature::I16 => Ok(Variant::I16(integer_from_json(
            value,
            path,
            'n',
            "INT16",
            i16::MIN.into(),
            i16::MAX.into(),
        )? as i16)),
        Signature::U16 => {
            Ok(Variant::U16(
                integer_from_json(value, path, 'q', "UINT16", 0, u16::MAX.into())? as u16,
            ))
        }
        Signature::I32 => Ok(Variant::I32(integer_from_json(
            value,
            path,
            'i',
            "INT32",
            i32::MIN.into(),
            i32::MAX.into(),
        )? as i32)),
        Signature::U32 => {
            Ok(Variant::U32(
                integer_from_json(value, path, 'u', "UINT32", 0, u32::MAX.into())? as u32,
            ))
        }
        Signature::I64 => Ok(Variant::I64(integer_from_json(
            value,
            path,
            'x',
            "INT64",
            i64::MIN.into(),
            i64::MAX.into(),
        )? as i64)),
        Signature::U64 => {
            Ok(Variant::U64(
                integer_from_json(value, path, 't', "UINT64", 0, u64::MAX.into())? as u64,
            ))
        }
        Signature::F64 => Ok(Variant::F64(double_from_json(value, path)?)),
        Signature::Str => {
            let text = string_from_json(value, path, 's', "STRING")?;
            Ok(Variant::Str(text.to_string().into()))
        }
        Signature::Signature => {
            let text = string_from_json(value, path, 'g', "SIGNATURE")?;
            let parsed = parse_single_signature(text)
                .map_err(|e| format!("{path}: invalid D-Bus signature value {text:?}: {e}"))?;
            Ok(Variant::Signature(parsed))
        }
        Signature::ObjectPath => {
            let text = string_from_json(value, path, 'o', "OBJECT_PATH")?;
            let parsed = ObjectPath::try_from(text.to_string())
                .map_err(|e| format!("{path}: invalid D-Bus object path {text:?}: {e}"))?;
            Ok(Variant::ObjectPath(parsed))
        }
        Signature::Variant => {
            let (inner_signature, inner_value) = parse_variant_wrapper(value, path)?;
            let inner = json_to_variant(
                inner_value,
                &inner_signature,
                &format!("{path} (variant content)"),
            )?;
            Ok(Variant::Variant(Box::new(inner)))
        }
        Signature::Array(child) => {
            let items = value.as_array().ok_or_else(|| {
                format!(
                    "{path}: expected a JSON array for D-Bus type `{signature}` (ARRAY of \
                     `{}`), got {}.",
                    child.signature(),
                    describe_json(value)
                )
            })?;
            let mut array = Array::new(child.signature());
            for (index, item) in items.iter().enumerate() {
                let item_path = format!("{path}[{index}]");
                array
                    .append(json_to_variant(item, child.signature(), &item_path)?)
                    .map_err(|e| format!("{item_path}: could not encode array element: {e}"))?;
            }
            Ok(Variant::Array(array))
        }
        Signature::Dict {
            key,
            value: value_signature,
        } => {
            if !is_basic_key(key.signature()) {
                return Err(format!(
                    "{path}: D-Bus dictionary key type `{}` is not a basic type. D-Bus dictionary \
                     keys must be basic types.",
                    key.signature()
                ));
            }

            let mut dict = Dict::new(key.signature(), value_signature.signature());
            match value {
                Value::Object(map) => {
                    for (key_text, item) in map {
                        let key_path = format!("{path}.key({key_text:?})");
                        let key_value = Value::String(key_text.clone());
                        let key_variant = json_to_variant(&key_value, key.signature(), &key_path)?;
                        if dict.iter().any(|(existing, _)| existing == &key_variant) {
                            return Err(format!(
                                "{path}: duplicate dictionary key {key_text:?} after converting \
                                 it to D-Bus type `{}`.",
                                key.signature()
                            ));
                        }
                        let item_path = format!("{path}[{key_text:?}]");
                        let item_variant =
                            json_to_variant(item, value_signature.signature(), &item_path)?;
                        dict.append(key_variant, item_variant).map_err(|e| {
                            format!("{item_path}: could not encode dictionary entry: {e}")
                        })?;
                    }
                }
                Value::Array(pairs) => {
                    for (index, pair) in pairs.iter().enumerate() {
                        let pair_path = format!("{path}[{index}]");
                        let pair = pair.as_array().ok_or_else(|| {
                            format!(
                                "{pair_path}: expected a two-element JSON array [key, value] for \
                                 a D-Bus dictionary entry, got {}.",
                                describe_json(pair)
                            )
                        })?;
                        if pair.len() != 2 {
                            return Err(format!(
                                "{pair_path}: expected exactly two elements [key, value] for a \
                                 D-Bus dictionary entry, got {}.",
                                pair.len()
                            ));
                        }
                        let key_path = format!("{pair_path}[0]");
                        let item_path = format!("{pair_path}[1]");
                        let key_variant = json_to_variant(&pair[0], key.signature(), &key_path)?;
                        if dict.iter().any(|(existing, _)| existing == &key_variant) {
                            return Err(format!(
                                "{key_path}: duplicate dictionary key after converting it to D-Bus \
                                 type `{}`.",
                                key.signature()
                            ));
                        }
                        let item_variant =
                            json_to_variant(&pair[1], value_signature.signature(), &item_path)?;
                        dict.append(key_variant, item_variant).map_err(|e| {
                            format!("{pair_path}: could not encode dictionary entry: {e}")
                        })?;
                    }
                }
                other => {
                    return Err(format!(
                        "{path}: expected a JSON object or an array of [key, value] pairs for \
                         D-Bus dictionary type `{signature}`, got {}.",
                        describe_json(other)
                    ));
                }
            }
            Ok(Variant::Dict(dict))
        }
        Signature::Structure(fields) => {
            if fields.is_empty() {
                return Err(format!(
                    "{path}: D-Bus empty struct `{signature}` is not supported."
                ));
            }
            let items = value.as_array().ok_or_else(|| {
                format!(
                    "{path}: expected a JSON array with {} field(s) for D-Bus struct \
                     `{signature}`, got {}.",
                    fields.len(),
                    describe_json(value)
                )
            })?;
            if items.len() != fields.len() {
                return Err(format!(
                    "{path}: D-Bus struct `{signature}` has {} field(s), but the JSON array has \
                     {}.",
                    fields.len(),
                    items.len()
                ));
            }
            let mut builder = StructureBuilder::new();
            for (index, (item, field_signature)) in items.iter().zip(fields.iter()).enumerate() {
                let field_path = format!("{path}[{index}]");
                builder =
                    builder.append_field(json_to_variant(item, field_signature, &field_path)?);
            }
            let structure = builder.build().map_err(|e| {
                format!("{path}: failed to construct D-Bus struct `{signature}`: {e}")
            })?;
            Ok(Variant::Structure(structure))
        }
        Signature::Unit => Err(format!(
            "{path}: D-Bus type `()` (empty/unit) cannot be used as a method argument."
        )),
        #[cfg(unix)]
        Signature::Fd => Err(format!(
            "{path}: D-Bus type `h` (UNIX_FD) cannot be sent through this MCP server: JSON tool \
             arguments cannot carry an open file descriptor."
        )),
    }
}

fn parse_variant_wrapper<'a>(
    value: &'a Value,
    path: &str,
) -> Result<(Signature, &'a Value), String> {
    let map = value
        .as_object()
        .ok_or_else(|| variant_error(value, path))?;
    if map.len() != 1 {
        return Err(variant_error(value, path));
    }
    let (key, inner_value) = map.iter().next().expect("map length was checked");
    let Some(signature_text) = key.strip_prefix('$') else {
        return Err(variant_error(value, path));
    };
    let inner_signature = parse_single_signature(signature_text)
        .map_err(|e| format!("{path}: invalid variant wrapper key {key:?}: {e}"))?;
    Ok((inner_signature, inner_value))
}

fn variant_error(value: &Value, path: &str) -> String {
    format!(
        "{path}: expected a typed variant wrapper for D-Bus type `v`, got {}. A variant's inner \
         type cannot be inferred from the method signature; use a single-key object whose key is \
         `$` followed by a D-Bus signature, for example {{\"$s\": \"hello\"}}, {{\"$u\": 42}}, \
         {{\"$as\": [\"a\", \"b\"]}}, or {{\"$a{{sv}}\": {{...}}}}.",
        describe_json(value)
    )
}

fn is_basic_key(signature: &Signature) -> bool {
    match signature {
        Signature::U8
        | Signature::Bool
        | Signature::I16
        | Signature::U16
        | Signature::I32
        | Signature::U32
        | Signature::I64
        | Signature::U64
        | Signature::F64
        | Signature::Str
        | Signature::Signature
        | Signature::ObjectPath => true,
        #[cfg(unix)]
        Signature::Fd => true,
        _ => false,
    }
}

fn string_from_json<'a>(
    value: &'a Value,
    path: &str,
    code: char,
    type_name: &str,
) -> Result<&'a str, String> {
    value.as_str().ok_or_else(|| {
        format!(
            "{path}: expected a JSON string for D-Bus type `{code}` ({type_name}), got {}.",
            describe_json(value)
        )
    })
}

fn bool_from_json(value: &Value, path: &str) -> Result<bool, String> {
    match value {
        Value::Bool(value) => Ok(*value),
        Value::String(text) => match text.trim().to_ascii_lowercase().as_str() {
            "true" | "yes" | "on" | "1" => Ok(true),
            "false" | "no" | "off" | "0" => Ok(false),
            _ => Err(format!(
                "{path}: expected D-Bus type `b` (BOOLEAN), but string {text:?} is not a \
                 boolean. Use a JSON boolean, or one of true/false/yes/no/on/off/1/0."
            )),
        },
        other => Err(format!(
            "{path}: expected a JSON boolean for D-Bus type `b` (BOOLEAN), got {}.",
            describe_json(other)
        )),
    }
}

fn integer_from_json(
    value: &Value,
    path: &str,
    code: char,
    type_name: &str,
    min: i128,
    max: i128,
) -> Result<i128, String> {
    let parsed = match value {
        Value::Number(number) => {
            if let Some(unsigned) = number.as_u64() {
                i128::from(unsigned)
            } else if let Some(signed) = number.as_i64() {
                i128::from(signed)
            } else if let Some(float) = number.as_f64() {
                if !float.is_finite() || float.fract() != 0.0 {
                    return Err(format!(
                        "{path}: expected D-Bus type `{code}` ({type_name}), but JSON number \
                         {number} is not an integer."
                    ));
                }
                float as i128
            } else {
                return Err(format!(
                    "{path}: expected D-Bus type `{code}` ({type_name}), but JSON number \
                     {number} is out of range."
                ));
            }
        }
        Value::String(text) => text.trim().parse::<i128>().map_err(|e| {
            format!(
                "{path}: expected D-Bus type `{code}` ({type_name}), but string {text:?} is not \
                 a valid decimal integer: {e}"
            )
        })?,
        other => {
            return Err(format!(
                "{path}: expected a JSON integer (or decimal string) for D-Bus type `{code}` \
                 ({type_name}), got {}.",
                describe_json(other)
            ));
        }
    };
    if parsed < min || parsed > max {
        return Err(format!(
            "{path}: value {parsed} is out of range for D-Bus type `{code}` ({type_name}); \
             expected {min}..={max}."
        ));
    }
    Ok(parsed)
}

fn double_from_json(value: &Value, path: &str) -> Result<f64, String> {
    match value {
        Value::Number(number) => number.as_f64().ok_or_else(|| {
            format!(
                "{path}: expected D-Bus type `d` (DOUBLE), but JSON number {number} cannot be \
                 represented as a double."
            )
        }),
        Value::String(text) => text.trim().parse::<f64>().map_err(|e| {
            format!(
                "{path}: expected D-Bus type `d` (DOUBLE), but string {text:?} is not a valid \
                 number: {e}"
            )
        }),
        other => Err(format!(
            "{path}: expected a JSON number (or decimal string) for D-Bus type `d` (DOUBLE), \
             got {}.",
            describe_json(other)
        )),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn single(signature: &str) -> Signature {
        parse_single_signature(signature).unwrap()
    }

    #[test]
    fn parses_body_signatures() {
        assert!(parse_method_signature("").unwrap().is_empty());
        assert_eq!(parse_method_signature("s").unwrap()[0], Signature::Str);
        assert_eq!(
            parse_method_signature("su")
                .unwrap()
                .iter()
                .map(ToString::to_string)
                .collect::<Vec<_>>(),
            vec!["s", "u"]
        );
        assert_eq!(
            parse_method_signature("(su)").unwrap()[0].to_string(),
            "(su)"
        );
        assert_eq!(
            parse_method_signature("a{sv}").unwrap()[0].to_string(),
            "a{sv}"
        );
    }

    #[test]
    fn rejects_invalid_signatures() {
        assert!(parse_method_signature("z").is_err());
        assert!(parse_method_signature("a").is_err());
        assert!(parse_single_signature("su").is_err());
    }

    #[test]
    fn converts_scalars() {
        let u = json_to_variant(&json!(42), &single("u"), "argument 0").unwrap();
        assert_eq!(u, Variant::U32(42));
        let b = json_to_variant(&json!("yes"), &single("b"), "argument 0").unwrap();
        assert_eq!(b, Variant::Bool(true));
        let s = json_to_variant(&json!("hello"), &single("s"), "argument 0").unwrap();
        assert_eq!(s, Variant::Str("hello".into()));
        let o = json_to_variant(&json!("/org/foo"), &single("o"), "argument 0").unwrap();
        assert_eq!(
            o.value_signature().to_string(),
            "o",
            "object path should keep its D-Bus signature"
        );
    }

    #[test]
    fn accepts_large_integers_as_strings() {
        let value =
            json_to_variant(&json!("18446744073709551615"), &single("t"), "argument 0").unwrap();
        assert_eq!(value, Variant::U64(u64::MAX));
    }

    #[test]
    fn rejects_out_of_range_and_wrong_types() {
        let err = json_to_variant(&json!(256), &single("y"), "argument 0").unwrap_err();
        assert!(err.contains("out of range"), "{err}");
        let err = json_to_variant(&json!(null), &single("s"), "argument 0").unwrap_err();
        assert!(err.contains("expected a JSON string"), "{err}");
        let err = json_to_variant(&json!(true), &single("u"), "argument 0").unwrap_err();
        assert!(err.contains("expected a JSON integer"), "{err}");
    }

    #[test]
    fn converts_arrays_and_empty_arrays() {
        let value =
            json_to_variant(&json!(["hello", "world"]), &single("as"), "argument 0").unwrap();
        assert_eq!(value.value_signature().to_string(), "as");
        match value {
            Variant::Array(array) => {
                assert_eq!(array.len(), 2);
                assert_eq!(array.inner()[0], Variant::Str("hello".into()));
            }
            other => panic!("expected array, got {other:?}"),
        }

        let empty = json_to_variant(&json!([]), &single("as"), "argument 0").unwrap();
        match empty {
            Variant::Array(array) => assert!(array.is_empty()),
            other => panic!("expected array, got {other:?}"),
        }
    }

    #[test]
    fn converts_structs_and_nested_arrays() {
        let value = json_to_variant(&json!(["hello", 42]), &single("(su)"), "argument 0").unwrap();
        assert_eq!(value.value_signature().to_string(), "(su)");

        let nested = json_to_variant(&json!([["a"], ["b"]]), &single("aas"), "argument 0").unwrap();
        assert_eq!(nested.value_signature().to_string(), "aas");

        let err = json_to_variant(&json!(["hello"]), &single("(su)"), "argument 0").unwrap_err();
        assert!(err.contains("has 2 field(s)"), "{err}");
    }

    #[test]
    fn converts_string_key_dictionaries() {
        let value = json_to_variant(
            &json!({"name": "John", "city": "NYC"}),
            &single("a{ss}"),
            "argument 0",
        )
        .unwrap();
        assert_eq!(value.value_signature().to_string(), "a{ss}");
        let empty = json_to_variant(&json!({}), &single("a{ss}"), "argument 0").unwrap();
        assert_eq!(empty.value_signature().to_string(), "a{ss}");
    }

    #[test]
    fn converts_non_string_key_dictionaries() {
        let value = json_to_variant(&json!({"1": "one"}), &single("a{us}"), "argument 0").unwrap();
        assert_eq!(value.value_signature().to_string(), "a{us}");

        let pairs = json_to_variant(&json!([[1, "one"]]), &single("a{us}"), "argument 0").unwrap();
        assert_eq!(pairs.value_signature().to_string(), "a{us}");
    }

    #[test]
    fn requires_typed_variant_wrappers() {
        let value = json_to_variant(&json!({"$s": "hello"}), &single("v"), "argument 0").unwrap();
        assert_eq!(value.value_signature().to_string(), "v");
        match value {
            Variant::Variant(inner) => assert_eq!(*inner, Variant::Str("hello".into())),
            other => panic!("expected variant, got {other:?}"),
        }

        let value =
            json_to_variant(&json!({"key": {"$u": 2}}), &single("a{sv}"), "argument 0").unwrap();
        assert_eq!(value.value_signature().to_string(), "a{sv}");

        let err = json_to_variant(&json!("hello"), &single("v"), "argument 0").unwrap_err();
        assert!(err.contains("typed variant wrapper"), "{err}");
        assert!(err.contains("$s"), "{err}");
    }

    #[test]
    fn rejects_invalid_variant_wrappers() {
        let err =
            json_to_variant(&json!({"$su": "hello"}), &single("v"), "argument 0").unwrap_err();
        assert!(err.contains("exactly one complete type"), "{err}");
        let err = json_to_variant(&json!({"s": "hello"}), &single("v"), "argument 0").unwrap_err();
        assert!(err.contains("typed variant wrapper"), "{err}");
    }

    #[test]
    fn extracts_input_signatures_from_introspection() {
        let xml = r#"
            <node>
              <interface name="io.example.Control">
                <method name="SetMode">
                  <arg name="mode" type="s" direction="in"/>
                </method>
                <method name="Get">
                  <arg name="name" type="s" direction="out"/>
                  <arg name="first" type="s"/>
                  <arg name="second" type="u"/>
                </method>
                <method name="Ping"/>
              </interface>
            </node>
        "#;

        let signatures = input_signatures_from_xml(xml, "io.example.Control", "SetMode").unwrap();
        assert_eq!(
            signatures
                .iter()
                .map(ToString::to_string)
                .collect::<Vec<_>>(),
            vec!["s"]
        );

        let signatures = input_signatures_from_xml(xml, "io.example.Control", "Get").unwrap();
        assert_eq!(
            signatures
                .iter()
                .map(ToString::to_string)
                .collect::<Vec<_>>(),
            vec!["s", "u"]
        );

        let signatures = input_signatures_from_xml(xml, "io.example.Control", "Ping").unwrap();
        assert!(signatures.is_empty());
    }

    #[test]
    fn reports_missing_interface_and_method() {
        let xml = r#"
            <node>
              <interface name="io.example.Control">
                <method name="Ping"/>
              </interface>
            </node>
        "#;
        let err = input_signatures_from_xml(xml, "io.example.Missing", "Ping").unwrap_err();
        assert!(err.contains("Available interfaces"), "{err}");
        assert!(err.contains("io.example.Control"), "{err}");

        let err = input_signatures_from_xml(xml, "io.example.Control", "Missing").unwrap_err();
        assert!(err.contains("Methods"), "{err}");
        assert!(err.contains("Ping"), "{err}");
    }

    #[test]
    fn lists_methods_and_signatures_from_introspection() {
        let xml = r#"
            <node>
              <interface name="io.example.Control">
                <method name="SetMode">
                  <arg name="mode" type="s" direction="in"/>
                </method>
                <method name="Get">
                  <arg name="name" type="s" direction="out"/>
                  <arg name="first" type="s"/>
                  <arg name="second" type="u"/>
                </method>
                <method name="Ping"/>
              </interface>
            </node>
        "#;

        let interfaces = list_methods_from_xml(xml, None).unwrap();
        assert_eq!(interfaces.len(), 1);
        assert_eq!(interfaces[0].name, "io.example.Control");
        assert_eq!(interfaces[0].methods.len(), 3);

        let set_mode = interfaces[0]
            .methods
            .iter()
            .find(|method| method.name == "SetMode")
            .unwrap();
        assert_eq!(set_mode.input_signature, "s");
        assert_eq!(
            set_mode.inputs,
            vec![ArgInfo {
                name: Some("mode".to_string()),
                ty: "s".to_string(),
            }]
        );
        assert_eq!(set_mode.output_signature, "");
        assert!(set_mode.outputs.is_empty());

        let get = interfaces[0]
            .methods
            .iter()
            .find(|method| method.name == "Get")
            .unwrap();
        assert_eq!(get.input_signature, "su");
        assert_eq!(get.output_signature, "s");
        assert_eq!(
            get.inputs,
            vec![
                ArgInfo {
                    name: Some("first".to_string()),
                    ty: "s".to_string(),
                },
                ArgInfo {
                    name: Some("second".to_string()),
                    ty: "u".to_string(),
                },
            ]
        );
        assert_eq!(
            get.outputs,
            vec![ArgInfo {
                name: Some("name".to_string()),
                ty: "s".to_string(),
            }]
        );

        let filtered = list_methods_from_xml(xml, Some("io.example.Control")).unwrap();
        assert_eq!(filtered.len(), 1);

        let err = list_methods_from_xml(xml, Some("io.example.Missing")).unwrap_err();
        assert!(err.contains("Available interfaces"), "{err}");
        assert!(err.contains("io.example.Control"), "{err}");
    }

    #[test]
    fn builds_bodies_with_argument_count_checks() {
        let signatures = parse_method_signature("su").unwrap();
        assert!(build_body(&[json!("hello"), json!(42)], &signatures).is_ok());
        let err = build_body(&[json!("hello")], &signatures).unwrap_err();
        assert!(err.contains("expected 2 argument(s)"), "{err}");
        assert!(
            build_body(&[], &parse_method_signature("").unwrap())
                .unwrap()
                .is_none()
        );
    }
}
