//! Normalizes tool arguments against the client-provided JSON schema.
//!
//! Some OpenAI-compatible providers double-encode collection arguments (for
//! example `CreatePlan.todos`). Decode only where the client's schema
//! explicitly requires a collection; strings, unknown fields and ambiguous
//! schemas retain their exact meaning.

use serde_json::Value;

const MAX_DEPTH: usize = 64;

pub(crate) fn normalize(arguments: &mut Value, schema: &Value) {
    let schema = unwrap_schema(schema);
    normalize_value(arguments, schema, 0);
}

/// Cursor can send `AgentTool.parameters` as `{"jsonSchema": {...}}` instead
/// of the JSON schema itself. Unwrap only that exact outer container.
fn unwrap_schema(schema: &Value) -> &Value {
    let Some(object) = schema.as_object() else {
        return schema;
    };
    if object.len() == 1 {
        if let Some(inner) = object.get("jsonSchema") {
            return inner;
        }
    }
    schema
}

fn normalize_value(value: &mut Value, schema: &Value, depth: usize) {
    if depth >= MAX_DEPTH {
        return;
    }
    let Some(schema) = schema.as_object() else {
        return;
    };
    // Do not choose a branch of a union or override a schema constraint.
    for key in ["anyOf", "oneOf", "allOf", "$ref", "enum", "const"] {
        if schema.contains_key(key) {
            return;
        }
    }
    let kind = schema.get("type").and_then(Value::as_str);
    if let Value::String(text) = value {
        if matches!(kind, Some("array") | Some("object")) {
            if numbers_round_trip(text) {
                if let Ok(parsed) = serde_json::from_str::<Value>(text) {
                    let matches_kind = (kind == Some("array") && parsed.is_array())
                        || (kind == Some("object") && parsed.is_object());
                    if matches_kind {
                        *value = parsed;
                    }
                }
            }
        }
        return;
    }
    match value {
        Value::Object(members) if kind == Some("object") => {
            // Pattern schemas can overlap named properties, and matching keys
            // do not use additionalProperties. Without ECMA-262 pattern
            // matching and schema conjunction evaluation, leave every
            // member's value intact.
            if schema.contains_key("patternProperties") {
                return;
            }
            let properties = schema.get("properties").and_then(Value::as_object);
            let additional = schema.get("additionalProperties");
            for (key, child) in members.iter_mut() {
                let child_schema = properties
                    .and_then(|properties| properties.get(key))
                    .or(additional);
                if let Some(child_schema) = child_schema {
                    normalize_value(child, child_schema, depth + 1);
                }
            }
        }
        Value::Array(items) if kind == Some("array") => {
            let prefix = schema.get("prefixItems").and_then(Value::as_array);
            let items_schema = schema.get("items");
            for (index, child) in items.iter_mut().enumerate() {
                let child_schema = prefix.and_then(|prefix| prefix.get(index)).or(items_schema);
                if let Some(child_schema) = child_schema {
                    normalize_value(child, child_schema, depth + 1);
                }
            }
        }
        _ => {}
    }
}

/// The native structured tool response uses doubles. Do not turn a string
/// into a collection if JSON -> float64 -> JSON would change a number:
/// Cursor could execute a different ID than the one retained in history.
///
/// serde_json is built without arbitrary precision, so reject any literal
/// that cannot survive a double exactly: more than 15 significant digits, or
/// an exponent outside the range Cursor itself accepts.
fn numbers_round_trip(text: &str) -> bool {
    let bytes = text.as_bytes();
    let mut index = 0;
    let mut in_string = false;
    while index < bytes.len() {
        let byte = bytes[index];
        if in_string {
            match byte {
                b'\\' => index += 2,
                b'"' => {
                    in_string = false;
                    index += 1;
                }
                _ => index += 1,
            }
            continue;
        }
        match byte {
            b'"' => {
                in_string = true;
                index += 1;
            }
            b'-' | b'0'..=b'9' => {
                let start = index;
                index += 1;
                while index < bytes.len()
                    && matches!(bytes[index], b'0'..=b'9' | b'.' | b'e' | b'E' | b'+' | b'-')
                {
                    index += 1;
                }
                if !safe_number(&text[start..index]) {
                    return false;
                }
            }
            _ => index += 1,
        }
    }
    true
}

fn safe_number(token: &str) -> bool {
    let mut significant = 0;
    let mut seen_non_zero = false;
    let mut exponent = 0_i32;
    let mut in_exponent = false;
    let mut exponent_sign = 1_i32;
    for byte in token.bytes() {
        match byte {
            b'-' | b'+' if in_exponent => {
                exponent_sign = if byte == b'-' { -1 } else { 1 };
            }
            b'e' | b'E' => in_exponent = true,
            b'.' => {}
            b'0'..=b'9' if in_exponent => {
                exponent = exponent
                    .saturating_mul(10)
                    .saturating_add(i32::from(byte - b'0'));
            }
            b'0'..=b'9' => {
                if byte != b'0' || seen_non_zero {
                    seen_non_zero = true;
                    significant += 1;
                }
            }
            _ => {}
        }
    }
    significant <= 15 && exponent.saturating_mul(exponent_sign).abs() <= 1000
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn decodes_a_double_encoded_collection_when_the_schema_requires_it() {
        let schema = json!({
            "type": "object",
            "properties": {
                "todos": {
                    "type": "array",
                    "items": {"type": "object", "properties": {"id": {"type": "string"}}}
                }
            }
        });
        let mut arguments = json!({"todos": "[{\"id\":\"a\"}]"});
        normalize(&mut arguments, &schema);
        assert_eq!(arguments["todos"], json!([{"id": "a"}]));
    }

    #[test]
    fn leaves_plain_strings_and_ambiguous_schemas_untouched() {
        let schema = json!({"type": "object", "properties": {"todos": {"type": "string"}}});
        let mut arguments = json!({"todos": "[{\"id\":\"a\"}]"});
        normalize(&mut arguments, &schema);
        assert_eq!(arguments["todos"], json!("[{\"id\":\"a\"}]"));

        let union = json!({"type": "object", "properties": {"todos": {"anyOf": [{"type": "array"}, {"type": "string"}]}}});
        let mut arguments = json!({"todos": "[1]"});
        normalize(&mut arguments, &union);
        assert_eq!(arguments["todos"], json!("[1]"));
    }

    #[test]
    fn unwraps_the_json_schema_container() {
        let schema =
            json!({"jsonSchema": {"type": "object", "properties": {"todos": {"type": "array"}}}});
        let mut arguments = json!({"todos": "[1]"});
        normalize(&mut arguments, &schema);
        assert_eq!(arguments["todos"], json!([1]));
    }

    #[test]
    fn rejects_numbers_that_would_lose_precision() {
        let schema = json!({"type": "array"});
        let mut arguments = json!("[12345678901234567]");
        normalize(&mut arguments, &schema);
        assert_eq!(arguments, json!("[12345678901234567]"));

        let mut safe = json!("[123]");
        normalize(&mut safe, &schema);
        assert_eq!(safe, json!([123]));
    }
}
