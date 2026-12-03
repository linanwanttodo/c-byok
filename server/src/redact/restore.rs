//! 流式还原：占位符可能被拆到多个增量里，按文本流缓冲后再替换。

use std::collections::HashMap;
use std::sync::OnceLock;

use regex::Regex;

use crate::provider::ModelEvent;

use super::lookup;

/// 一个文本流最多缓存多少个字符再判断是否还是半个占位符。
const MAX_HELD: usize = 48;

#[derive(Default)]
pub struct Redactor {
    text: StreamBuffer,
    thinking: StreamBuffer,
    tools: HashMap<usize, StreamBuffer>,
}

#[derive(Default)]
struct StreamBuffer {
    pending: String,
}

impl StreamBuffer {
    /// 追加增量，返回可以安全发出的文本（已还原）。
    fn push(&mut self, delta: &str) -> Option<String> {
        self.pending.push_str(delta);
        let hold = self.hold_from();
        if hold == 0 {
            return None;
        }
        let emit: String = self.pending.drain(..hold).collect();
        Some(restore(&emit))
    }

    /// 尾部从哪个字节开始必须留在缓冲区里。
    fn hold_from(&self) -> usize {
        if let Some(start) = self.pending.rfind("{{") {
            let tail = &self.pending[start..];
            if !tail.contains("}}") && tail.len() <= MAX_HELD {
                return start;
            }
        }
        if self.pending.ends_with('{') {
            return self.pending.len() - 1;
        }
        self.pending.len()
    }

    fn flush(&mut self) -> Option<String> {
        if self.pending.is_empty() {
            return None;
        }
        let pending = std::mem::take(&mut self.pending);
        Some(restore(&pending))
    }
}

pub fn restore(text: &str) -> String {
    static PLACEHOLDER: OnceLock<Regex> = OnceLock::new();
    let regex = PLACEHOLDER.get_or_init(|| {
        Regex::new(r"\{\{([A-Z_]+)_([0-9a-f]{8})\}\}").expect("placeholder regex")
    });
    regex
        .replace_all(text, |captures: &regex::Captures<'_>| {
            let placeholder = captures.get(0).expect("whole match").as_str();
            lookup(placeholder).unwrap_or_else(|| placeholder.to_string())
        })
        .into_owned()
}

impl Redactor {
    pub fn restore_event(&mut self, event: ModelEvent) -> Vec<ModelEvent> {
        match event {
            ModelEvent::TextDelta(delta) => self
                .text
                .push(&delta)
                .map(|text| vec![ModelEvent::TextDelta(text)])
                .unwrap_or_default(),
            ModelEvent::TextEnd => {
                let mut events = Vec::new();
                if let Some(text) = self.text.flush() {
                    events.push(ModelEvent::TextDelta(text));
                }
                events.push(ModelEvent::TextEnd);
                events
            }
            ModelEvent::ThinkingDelta(delta) => self
                .thinking
                .push(&delta)
                .map(|text| vec![ModelEvent::ThinkingDelta(text)])
                .unwrap_or_default(),
            ModelEvent::ThinkingEnd => {
                let mut events = Vec::new();
                if let Some(text) = self.thinking.flush() {
                    events.push(ModelEvent::ThinkingDelta(text));
                }
                events.push(ModelEvent::ThinkingEnd);
                events
            }
            ModelEvent::ToolCallArgumentsDelta { index, delta } => self
                .tools
                .entry(index)
                .or_default()
                .push(&delta)
                .map(|delta| vec![ModelEvent::ToolCallArgumentsDelta { index, delta }])
                .unwrap_or_default(),
            ModelEvent::ToolCallEnd { index } => {
                let mut events = Vec::new();
                if let Some(buffer) = self.tools.get_mut(&index) {
                    if let Some(delta) = buffer.flush() {
                        events.push(ModelEvent::ToolCallArgumentsDelta { index, delta });
                    }
                }
                self.tools.remove(&index);
                events.push(ModelEvent::ToolCallEnd { index });
                events
            }
            ModelEvent::Done(reason) => {
                let mut events = Vec::new();
                if let Some(text) = self.text.flush() {
                    events.push(ModelEvent::TextDelta(text));
                }
                if let Some(text) = self.thinking.flush() {
                    events.push(ModelEvent::ThinkingDelta(text));
                }
                let mut indices: Vec<usize> = self.tools.keys().copied().collect();
                indices.sort_unstable();
                for index in indices {
                    if let Some(buffer) = self.tools.get_mut(&index) {
                        if let Some(delta) = buffer.flush() {
                            events.push(ModelEvent::ToolCallArgumentsDelta { index, delta });
                        }
                    }
                }
                self.tools.clear();
                events.push(ModelEvent::Done(reason));
                events
            }
            other => vec![other],
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::provider::FinishReason;

    fn placeholder() -> String {
        super::super::remember("PHONE", "13800138000")
    }

    #[test]
    fn restores_placeholders_split_across_deltas() {
        let placeholder = placeholder();
        let split = placeholder.len() / 2;
        let mut redactor = Redactor::default();
        let mut out = String::new();
        for piece in [
            "call ".to_string(),
            placeholder[..split].to_string(),
            placeholder[split..].to_string(),
            " now".to_string(),
        ] {
            for event in redactor.restore_event(ModelEvent::TextDelta(piece)) {
                if let ModelEvent::TextDelta(text) = event {
                    out.push_str(&text);
                }
            }
        }
        for event in redactor.restore_event(ModelEvent::TextEnd) {
            if let ModelEvent::TextDelta(text) = event {
                out.push_str(&text);
            }
        }
        assert_eq!(out, "call 13800138000 now");
    }

    #[test]
    fn passes_through_text_without_placeholders() {
        let mut redactor = Redactor::default();
        let events = redactor.restore_event(ModelEvent::TextDelta("hello".into()));
        assert!(matches!(&events[0], ModelEvent::TextDelta(text) if text == "hello"));
    }

    #[test]
    fn restores_tool_arguments() {
        let placeholder = placeholder();
        let mut redactor = Redactor::default();
        let mut out = String::new();
        for event in redactor.restore_event(ModelEvent::ToolCallArgumentsDelta {
            index: 0,
            delta: format!("{{\"phone\":\"{placeholder}\"}}"),
        }) {
            if let ModelEvent::ToolCallArgumentsDelta { delta, .. } = event {
                out.push_str(&delta);
            }
        }
        for event in redactor.restore_event(ModelEvent::ToolCallEnd { index: 0 }) {
            if let ModelEvent::ToolCallArgumentsDelta { delta, .. } = event {
                out.push_str(&delta);
            }
        }
        assert_eq!(out, "{\"phone\":\"13800138000\"}");
    }

    #[test]
    fn flushes_on_done() {
        let mut redactor = Redactor::default();
        let events = redactor.restore_event(ModelEvent::TextDelta("hello {{PHON".into()));
        assert!(matches!(&events[0], ModelEvent::TextDelta(text) if text == "hello "));
        let events = redactor.restore_event(ModelEvent::Done(FinishReason::Stop));
        assert!(events
            .iter()
            .any(|event| matches!(event, ModelEvent::TextDelta(text) if text == "{{PHON")));
    }
}
