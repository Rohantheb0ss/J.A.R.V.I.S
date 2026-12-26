use serde_json::Value;
use std::collections::BTreeSet;

/// Checks the strict function schema shapes this client emits, using a decoded request.
pub(crate) fn assert_strict_namespace<'a>(request: &'a Value, name: &str) -> &'a [Value] {
    let [namespace] = request["tools"].as_array().expect("tools array").as_slice() else {
        panic!("expected one tool namespace");
    };
    assert_eq!(namespace["type"], "namespace");
    assert_eq!(namespace["name"], name);
    let functions = namespace["tools"].as_array().expect("nested tools array");
    assert!(!functions.is_empty());
    let mut names = BTreeSet::new();
    for function in functions {
        let name = function["name"].as_str().expect("function name");
        assert!(names.insert(name), "duplicate function {name}");
        assert_eq!(function["type"], "function", "{name}");
        assert_eq!(function["strict"], true, "{name}");
        let schema = &function["parameters"];
        assert_eq!(schema["type"], "object", "{name}");
        assert_eq!(schema["additionalProperties"], false, "{name}");
        let properties = schema["properties"].as_object().expect("properties object");
        let required_values = schema["required"].as_array().expect("required array");
        let required: BTreeSet<_> = required_values
            .iter()
            .map(|value| value.as_str().expect("required property name"))
            .collect();
        assert_eq!(required.len(), required_values.len(), "{name}");
        assert_eq!(
            required,
            properties.keys().map(String::as_str).collect(),
            "{name}"
        );
        for (field, property) in properties {
            let (kind, nullable) = match &property["type"] {
                Value::String(kind) => (kind.as_str(), false),
                Value::Array(types) if types.len() == 2 && types[1] == "null" => {
                    (types[0].as_str().expect("nullable property type"), true)
                }
                other => panic!("{name}.{field}: unexpected type {other}"),
            };
            if kind == "object" {
                let inner = serde_json::json!({"tools":[{"type":"namespace","name":name,"tools":[{
                    "type":"function","name":field,"strict":true,"parameters":property
                }]}]});
                assert_strict_namespace(&inner, name);
            } else if kind == "array" {
                let items = &property["items"];
                if items["type"] == "number" {
                    assert_eq!(
                        items,
                        &serde_json::json!({"type":"number"}),
                        "{name}.{field}.items"
                    );
                } else if items["type"] == "string" {
                    if let Some(choices) = items.get("enum") {
                        let values = choices.as_array().expect("string array enum choices");
                        assert!(
                            !values.is_empty() && values.iter().all(Value::is_string),
                            "{name}.{field}.items.enum"
                        );
                    }
                } else {
                    let inner = serde_json::json!({"tools":[{"type":"namespace","name":name,"tools":[{
                        "type":"function","name":field,"strict":true,"parameters":items
                    }]}]});
                    assert_strict_namespace(&inner, name);
                }
            } else {
                assert!(matches!(kind, "string" | "boolean" | "integer" | "number"));
            }
            if let Some(values) = property.get("enum") {
                let choices = values.as_array().unwrap_or_else(|| {
                    panic!("{name}.{field}.enum must be an array, got {values}")
                });
                assert!(!choices.is_empty(), "{name}.{field}.enum");
                assert!(
                    choices.iter().all(|choice| {
                        (nullable && choice.is_null())
                            || match kind {
                                "string" => choice.is_string(),
                                "boolean" => choice.is_boolean(),
                                "integer" => choice.is_i64() || choice.is_u64(),
                                "number" => choice.is_number(),
                                _ => false,
                            }
                    }),
                    "{name}.{field}.enum elements must match {kind}"
                );
            }
        }
    }
    functions
}
