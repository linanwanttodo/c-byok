//! 出站请求脱敏与入站响应还原。
//!
//! 发给模型厂商的文本里，手机号、API Key、密码等会被替换为
//! `{{KIND_xxxxxxxx}}` 占位符；厂商返回的流式增量再按同一张映射表还原。
//! 映射只存在于当前进程内存中，重启后占位符原样保留（不会泄漏原值）。

mod restore;
mod rules;
mod walk;

use std::collections::{BTreeMap, HashMap, VecDeque};
use std::sync::{Mutex, OnceLock};

use serde::Serialize;

pub use restore::Redactor;

use crate::model::ModelRequest;

const MAX_ENTRIES: usize = 100_000;

#[derive(Default)]
struct Store {
    values: HashMap<String, String>,
    order: VecDeque<String>,
    total: u64,
    by_kind: BTreeMap<String, u64>,
}

impl Store {
    fn remember(&mut self, kind: &str, value: &str) -> String {
        let placeholder = rules::placeholder(kind, value);
        if !self.values.contains_key(&placeholder) {
            self.values.insert(placeholder.clone(), value.to_string());
            self.order.push_back(placeholder.clone());
            while self.order.len() > MAX_ENTRIES {
                if let Some(oldest) = self.order.pop_front() {
                    self.values.remove(&oldest);
                }
            }
        }
        self.total += 1;
        *self.by_kind.entry(kind.to_string()).or_default() += 1;
        placeholder
    }

    fn lookup(&self, placeholder: &str) -> Option<&String> {
        self.values.get(placeholder)
    }
}

static STORE: OnceLock<Mutex<Store>> = OnceLock::new();

fn store() -> &'static Mutex<Store> {
    STORE.get_or_init(|| Mutex::new(Store::default()))
}

/// 把一个敏感值登记为占位符（同一值同一类别稳定）。
pub(crate) fn remember(kind: &str, value: &str) -> String {
    store()
        .lock()
        .expect("redact store lock")
        .remember(kind, value)
}

pub(crate) fn lookup(placeholder: &str) -> Option<String> {
    store()
        .lock()
        .expect("redact store lock")
        .lookup(placeholder)
        .cloned()
}

#[derive(Clone, Debug, Default, Serialize)]
pub struct RedactStats {
    pub total: u64,
    pub by_kind: BTreeMap<String, u64>,
}

pub fn stats() -> RedactStats {
    let store = store().lock().expect("redact store lock");
    RedactStats {
        total: store.total,
        by_kind: store.by_kind.clone(),
    }
}

/// 脱敏一段文本；返回替换后的文本（无命中时原样返回）。
pub fn mask_text(text: &str) -> String {
    rules::mask_text(text)
}

/// 脱敏整个请求：系统提示、用户消息、工具参数与工具结果。
pub fn redact_request(request: &mut ModelRequest) -> Redactor {
    walk::redact_request(request)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn same_value_gets_the_same_placeholder() {
        let first = mask_text("key sk-abcdefghijklmnopqrstuvwxyz");
        let second = mask_text("again sk-abcdefghijklmnopqrstuvwxyz");
        let placeholder = first
            .split_whitespace()
            .nth(1)
            .expect("placeholder")
            .to_string();
        assert!(second.contains(&placeholder), "{second}");
    }

    #[test]
    fn stats_count_each_replacement() {
        let before = stats().total;
        let _ = mask_text("13800138000");
        assert!(stats().total > before);
    }
}
