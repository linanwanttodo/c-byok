//! 遍历请求结构，只脱敏内容字段，保留模型、ID、签名等协议字段。

use serde_json::Value;

use crate::model::{ContentPart, ModelRequest, ProjectedContent};

use super::{mask_text, Redactor};

/// 协议字段原样保留：厂商靠它们识别模型、调用与签名。
const KEPT_KEYS: [&str; 10] = [
    "id",
    "model",
    "name",
    "url",
    "type",
    "role",
    "signature",
    "thoughtSignature",
    "thought_signature",
    "encrypted_content",
];

pub fn redact_request(request: &mut ModelRequest) -> Redactor {
    request.prompt.instructions = mask_text(&request.prompt.instructions);
    for message in &mut request.history {
        match &mut message.content {
            ProjectedContent::Parts(parts) => mask_parts(parts),
            ProjectedContent::Assistant { text, calls, .. } => {
                *text = mask_text(text);
                for call in calls {
                    mask_value(&mut call.arguments);
                }
            }
            ProjectedContent::ToolResult(result) => {
                result.content = mask_text(&result.content);
                mask_parts(&mut result.provider_parts);
            }
        }
    }
    Redactor::default()
}

fn mask_parts(parts: &mut [ContentPart]) {
    for part in parts {
        if let ContentPart::Text { text } = part {
            *text = mask_text(text);
        }
    }
}

fn mask_value(value: &mut Value) {
    match value {
        Value::String(text) => *text = mask_text(text),
        Value::Array(items) => {
            for item in items {
                mask_value(item);
            }
        }
        Value::Object(map) => {
            for (key, child) in map.iter_mut() {
                if KEPT_KEYS.contains(&key.as_str()) || key.ends_with("_id") {
                    continue;
                }
                mask_value(child);
            }
        }
        _ => {}
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::model::{ModelRequest, ModelSpec, ProjectedMessage, PromptSpec, Role};

    fn request_with_history() -> ModelRequest {
        ModelRequest {
            prompt: PromptSpec {
                instructions: "system".into(),
                tools: Vec::new(),
            },
            model: ModelSpec::new("test-model"),
            history: vec![ProjectedMessage {
                message_id: "m1".into(),
                role: Role::User,
                content: ProjectedContent::Parts(vec![ContentPart::Text {
                    text: "call 13800138000".into(),
                }]),
            }],
        }
    }

    #[test]
    fn masks_text_parts_but_keeps_message_ids() {
        let mut request = request_with_history();
        let _ = redact_request(&mut request);
        let ProjectedContent::Parts(parts) = &request.history[0].content else {
            panic!("parts");
        };
        let ContentPart::Text { text } = &parts[0] else {
            panic!("text");
        };
        assert!(text.contains("{{PHONE_"), "{text}");
        assert_eq!(request.history[0].message_id, "m1");
    }

    #[test]
    fn keeps_protocol_keys_inside_tool_arguments() {
        let mut value = serde_json::json!({
            "model": "gpt-5",
            "call_id": "abc",
            "payload": "13800138000",
        });
        mask_value(&mut value);
        assert_eq!(value["model"], "gpt-5");
        assert_eq!(value["call_id"], "abc");
        assert!(value["payload"]
            .as_str()
            .expect("payload")
            .contains("{{PHONE_"));
    }
}
