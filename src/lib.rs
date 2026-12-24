pub mod handler;
mod tools;

use anyhow::Error;
use std::collections::HashMap;
use std::hash::Hash;
use std::str::FromStr;
use zbus::wire::StructureBuilder;
use zbus::{ObjectPath, Signature, Structure, Variant};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Bus {
    Session,
    System,
}

impl Bus {
    pub fn from_name(value: &str) -> Result<Self, String> {
        match value {
            "session" => Ok(Self::Session),
            "system" => Ok(Self::System),
            other => Err(format!(
                "Unsupported bus '{}': expected 'session' or 'system'",
                other
            )),
        }
    }

    pub fn name(self) -> &'static str {
        match self {
            Self::Session => "session",
            Self::System => "system",
        }
    }
}

// Parse a string to a value of type T.
fn from_str<T>(v: &str) -> Result<T, Error>
where
    T: FromStr,
    <T as FromStr>::Err: std::fmt::Display,
{
    T::from_str(v).map_err(|e| anyhow::anyhow!("{}", e))
}

// Build a dictionary from a list of key-value pairs.
fn build_dict<K, V>(pairs: Vec<&str>) -> Result<HashMap<K, V>, Error>
where
    K: FromStr + Eq + Hash,
    V: FromStr,
    <K as FromStr>::Err: std::fmt::Display,
    <V as FromStr>::Err: std::fmt::Display,
{
    let mut dict = HashMap::new();
    for chunk in pairs.chunks(2) {
        let k = from_str::<K>(chunk[0])?;
        let v = from_str::<V>(chunk[1])?;
        dict.insert(k, v);
    }
    Ok(dict)
}

// Build a variant value from type and value strings.
fn build_variant(type_name: &str, value: &str) -> Result<Variant<'static>, Error> {
    match type_name {
        "int32" => Ok(Variant::I32(from_str::<i32>(value)?)),
        "uint32" => Ok(Variant::U32(from_str::<u32>(value)?)),
        "int64" => Ok(Variant::I64(from_str::<i64>(value)?)),
        "uint64" => Ok(Variant::U64(from_str::<u64>(value)?)),
        "int16" => Ok(Variant::I16(from_str::<i16>(value)?)),
        "uint16" => Ok(Variant::U16(from_str::<u16>(value)?)),
        "byte" => Ok(Variant::U8(from_str::<u8>(value)?)),
        "double" => Ok(Variant::F64(from_str::<f64>(value)?)),
        "boolean" | "bool" => Ok(Variant::Bool(from_str::<bool>(value)?)),
        "string" => Ok(Variant::Str(value.to_string().into())),
        "signature" => {
            let sig = Signature::try_from(value)
                .map_err(|e| anyhow::anyhow!("Invalid signature: {}", e))?;
            Ok(Variant::Signature(sig))
        }
        "objpath" => {
            let obj_path = ObjectPath::try_from(value.to_string())
                .map_err(|e| anyhow::anyhow!("Invalid object path: {}", e))?;
            Ok(Variant::ObjectPath(obj_path))
        }
        _ => Err(anyhow::anyhow!("Unsupported variant type: {}", type_name)),
    }
}

// Build a message body, parsing values from the arguments. Arguments encode the
// type of the value into the string itself in the format "type:value". All
// basic types are supported, as well as arrays of basic types.
fn build_body(args: Vec<&str>) -> Result<Structure<'static>, Error> {
    let mut builder = StructureBuilder::new();

    for arg in args {
        let (type_name, value) = arg.split_once(':').ok_or_else(|| {
            anyhow::anyhow!(
                "Invalid argument '{}': expected format: <type>:<value>",
                arg
            )
        })?;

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
                builder = builder.add_field(
                    Signature::try_from(value)
                        .map_err(|e| anyhow::anyhow!("Invalid signature: {}", e))?,
                )
            }
            "objpath" => {
                builder = builder.add_field(
                    ObjectPath::try_from(value.to_string())
                        .map_err(|e| anyhow::anyhow!("Invalid object path: {}", e))?,
                )
            }
            "string" => {
                builder = builder.add_field(value.to_string());
            }
            "variant" => {
                let (variant_type, variant_value) = {
                    let splits = value.splitn(2, ':').collect::<Vec<&str>>();
                    if splits.len() != 2 {
                        return Err(anyhow::anyhow!(
                            "Invalid variant format '{}': expected format: variant:<type>:<value>",
                            value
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
                        return Err(anyhow::anyhow!(
                            "Invalid array type '{}': expected format: array:<element_type>:<comma_separated_values>",
                            value
                        ));
                    }
                    (splits[0], splits[1].split(',').collect::<Vec<&str>>())
                };

                match element_type {
                    "int32" => {
                        let array: Result<Vec<i32>, Error> =
                            values.iter().map(|v| from_str::<i32>(v.trim())).collect();
                        builder = builder.add_field(array?);
                    }
                    "uint32" => {
                        let array: Result<Vec<u32>, Error> =
                            values.iter().map(|v| from_str::<u32>(v.trim())).collect();
                        builder = builder.add_field(array?);
                    }
                    "int64" => {
                        let array: Result<Vec<i64>, Error> =
                            values.iter().map(|v| from_str::<i64>(v.trim())).collect();
                        builder = builder.add_field(array?);
                    }
                    "uint64" => {
                        let array: Result<Vec<u64>, Error> =
                            values.iter().map(|v| from_str::<u64>(v.trim())).collect();
                        builder = builder.add_field(array?);
                    }
                    "int16" => {
                        let array: Result<Vec<i16>, Error> =
                            values.iter().map(|v| from_str::<i16>(v.trim())).collect();
                        builder = builder.add_field(array?);
                    }
                    "uint16" => {
                        let array: Result<Vec<u16>, Error> =
                            values.iter().map(|v| from_str::<u16>(v.trim())).collect();
                        builder = builder.add_field(array?);
                    }
                    "byte" => {
                        let array: Result<Vec<u8>, Error> =
                            values.iter().map(|v| from_str::<u8>(v.trim())).collect();
                        builder = builder.add_field(array?);
                    }
                    "double" => {
                        let array: Result<Vec<f64>, Error> =
                            values.iter().map(|v| from_str::<f64>(v.trim())).collect();
                        builder = builder.add_field(array?);
                    }
                    "boolean" | "bool" => {
                        let array: Result<Vec<bool>, Error> =
                            values.iter().map(|v| from_str::<bool>(v.trim())).collect();
                        builder = builder.add_field(array?);
                    }
                    "string" => {
                        let array: Vec<String> =
                            values.iter().map(|v| v.trim().to_string()).collect();
                        builder = builder.add_field(array);
                    }
                    "objpath" => {
                        let array: Result<Vec<ObjectPath>, Error> = values
                            .iter()
                            .map(|v| {
                                ObjectPath::try_from(v.trim().to_string()).map_err(|e| {
                                    anyhow::anyhow!("Invalid object path array value: {}", e)
                                })
                            })
                            .collect();
                        builder = builder.add_field(array?);
                    }
                    "signature" => {
                        let array: Result<Vec<Signature>, Error> = values
                            .iter()
                            .map(|v| from_str::<Signature>(v.trim()))
                            .collect();
                        builder = builder.add_field(array?);
                    }
                    "variant" => {
                        let array: Result<Vec<Variant<'static>>, Error> = values
                            .iter()
                            .map(|v| {
                                let (variant_type, variant_value) =
                                    v.split_once(':').ok_or_else(|| {
                                        anyhow::anyhow!(
                                            "Invalid variant format '{}': expected format: <type>:<value>",
                                            v
                                        )
                                    })?;
                                let variant_value = build_variant(variant_type, variant_value)?;
                                Ok(variant_value)
                            })
                            .collect();
                        builder = builder.add_field(array?);
                    }
                    _ => {
                        return Err(anyhow::anyhow!(
                            "Unsupported array element type: {}",
                            element_type
                        ));
                    }
                }
            }
            "dict" => {
                let (key_type, value_type, pairs) = {
                    let splits = value.splitn(3, ':').collect::<Vec<&str>>();
                    if splits.len() != 3 {
                        return Err(anyhow::anyhow!(
                            "Invalid dictionary type '{}': expected format: dict:<key_type>:<value_type>:<comma_separated_pairs>",
                            value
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
                    return Err(anyhow::anyhow!(
                        "Invalid dictionary type '{}': expected even number of pairs",
                        value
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
                        let mut dict: HashMap<String, Variant<'static>> = HashMap::new();
                        for chunk in pairs.chunks(2) {
                            let (key, variant_type, variant_value) = {
                                let (variant_type, variant_value) =
                                    chunk[1].split_once(':').ok_or_else(|| {
                                        anyhow::anyhow!(
                                            "Invalid variant format '{}': expected format: <type>:<value>",
                                            chunk[1]
                                        )
                                    })?;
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
                        return Err(anyhow::anyhow!(
                            "Unsupported dictionary key-value type combination: {}:{}",
                            key_type,
                            value_type
                        ));
                    }
                }
            }
            _ => {
                return Err(anyhow::anyhow!("Unsupported type: {}", type_name));
            }
        };
    }

    builder
        .build()
        .map_err(|e| anyhow::anyhow!("Failed to build message body: {}", e))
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
        assert_eq!(body.fields()[0], Variant::I32(42));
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
        assert_eq!(body.fields()[0], Variant::U32(42));
    }

    #[test]
    fn test_int64() {
        let args = vec!["int64:42"];
        let result = build_body(args);
        assert!(result.is_ok(), "Int64 parsing should succeed: {:?}", result);
        let body = result.unwrap();
        assert_eq!(body.fields()[0], Variant::I64(42));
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
        assert_eq!(body.fields()[0], Variant::U64(42));
    }

    #[test]
    fn test_int16() {
        let args = vec!["int16:42"];
        let result = build_body(args);
        assert!(result.is_ok(), "Int16 parsing should succeed: {:?}", result);
        let body = result.unwrap();
        assert_eq!(body.fields()[0], Variant::I16(42));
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
        assert_eq!(body.fields()[0], Variant::U16(42));
    }

    #[test]
    fn test_byte() {
        let args = vec!["byte:42"];
        let result = build_body(args);
        assert!(result.is_ok(), "Byte parsing should succeed: {:?}", result);
        let body = result.unwrap();
        assert_eq!(body.fields()[0], Variant::U8(42));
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
        assert_eq!(body.fields()[0], Variant::F64(42.0));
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
        assert_eq!(body.fields()[0], Variant::Bool(true));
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
            Variant::Signature(Signature::try_from("s").unwrap())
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
            Variant::ObjectPath(ObjectPath::try_from("/org/freedesktop/systemd1").unwrap())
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
        assert_eq!(body.fields()[0], Variant::Str(String::from("hello").into()));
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
            Variant::Array(zbus::Array::from(vec!["hello", "world"])),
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
            Variant::Array(zbus::Array::from(vec![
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
            Variant::Array(zbus::Array::from(vec![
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
            Variant::Array(zbus::Array::from(vec![
                Variant::Str(String::from("hello").into()),
                Variant::Str(String::from("world").into()),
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

    #[test]
    fn test_argument_missing_type_separator() {
        let args = vec!["string"];
        let result = build_body(args);
        assert!(
            result.is_err(),
            "Argument without a type separator should fail"
        );
    }

    #[test]
    fn test_variant_array_missing_type_separator() {
        let args = vec!["array:variant:string"];
        let result = build_body(args);
        assert!(
            result.is_err(),
            "Variant array element without a type separator should fail"
        );
    }

    #[test]
    fn test_dictionary_variant_missing_type_separator() {
        let args = vec!["dict:string:variant:\"name\",\"string\""];
        let result = build_body(args);
        assert!(
            result.is_err(),
            "Variant dictionary value without a type separator should fail"
        );
    }
}
