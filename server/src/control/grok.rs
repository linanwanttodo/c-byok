//! Bridges active Cursor conversations to the mobile WebSocket gateway.

use serde_json::{json, Value};
use std::{collections::HashMap, sync::Mutex};
use tokio::sync::mpsc;
use tokio_util::sync::CancellationToken;

use crate::{
    control::ControlService,
    cursor::{live::LiveEvent, TransportRegistry},
    sessions,
};

#[derive(Default)]
pub struct Subscriptions {
    tokens: Mutex<HashMap<String, CancellationToken>>,
}

impl Subscriptions {
    fn replace(&self, conversation_id: String, token: CancellationToken) {
        let previous = self
            .tokens
            .lock()
            .expect("grok subscriptions")
            .insert(conversation_id, token);
        if let Some(previous) = previous {
            previous.cancel();
        }
    }

    fn remove(&self, conversation_id: &str) -> bool {
        let token = self
            .tokens
            .lock()
            .expect("grok subscriptions")
            .remove(conversation_id);
        match token {
            Some(token) => {
                token.cancel();
                true
            }
            None => false,
        }
    }
}

impl Drop for Subscriptions {
    fn drop(&mut self) {
        for (_, token) in self.tokens.lock().expect("grok subscriptions").drain() {
            token.cancel();
        }
    }
}

pub async fn sessions(service: &ControlService) -> Value {
    let Some(registry) = registry(service) else {
        return unavailable();
    };
    let active = registry.conversations().active().await;
    let ids = active
        .iter()
        .map(|run| run.conversation_id.clone())
        .collect::<Vec<_>>();
    let titles = sessions::active_titles(service.store(), &ids)
        .await
        .unwrap_or_default();
    let sessions = active
        .into_iter()
        .map(|run| {
            let title = titles
                .get(&run.conversation_id)
                .map(|title| title.trim())
                .filter(|title| !title.is_empty())
                .map(str::to_string)
                .unwrap_or_else(|| short_id(&run.conversation_id));
            json!({
                "conversationId": run.conversation_id,
                "runId": run.run_id,
                "title": title,
                "startedAtMs": run.started_at_ms,
                "lastActivityMs": run.last_activity_ms,
            })
        })
        .collect::<Vec<_>>();
    json!({ "type": "grok_sessions", "data": { "sessions": sessions } })
}

pub async fn send(service: &ControlService, request: &Value) -> Value {
    let Some(registry) = registry(service) else {
        return unavailable();
    };
    let conversation_id = match required_str(request, "conversationId") {
        Ok(value) => value,
        Err(error) => return error,
    };
    let text = request
        .get("data")
        .and_then(|data| data.get("text"))
        .and_then(Value::as_str)
        .unwrap_or_default();
    match registry
        .conversations()
        .send_user_message(conversation_id, text)
        .await
    {
        Ok(message_id) => json!({
            "type": "grok_send",
            "data": {
                "conversationId": conversation_id,
                "messageId": message_id,
            }
        }),
        Err(error) => error_value(&error),
    }
}

pub async fn subscribe(
    service: &ControlService,
    request: &Value,
    subscriptions: &Subscriptions,
    output: &mpsc::Sender<String>,
) -> Value {
    let Some(registry) = registry(service) else {
        return unavailable();
    };
    let conversation_id = match required_str(request, "conversationId") {
        Ok(value) => value,
        Err(error) => return error,
    };
    if !registry
        .conversations()
        .active()
        .await
        .iter()
        .any(|run| run.conversation_id == conversation_id)
    {
        return error_value(&format!(
            "Cursor conversation {conversation_id} is not active"
        ));
    }
    let mut events = registry.live().subscribe();
    // 订阅后再确认一次状态：检查与订阅之间 run 可能已经结束，此时 ended 事件
    // 不会再发到新订阅者，必须主动补一条。
    let still_active = registry
        .conversations()
        .active()
        .await
        .iter()
        .any(|run| run.conversation_id == conversation_id);
    let token = CancellationToken::new();
    let task_token = token.clone();
    let conversation = conversation_id.to_string();
    let output = output.clone();
    tokio::spawn(async move {
        let status = LiveEvent::RunStatus {
            conversation_id: conversation.clone(),
            status: if still_active { "active" } else { "ended" },
        };
        if !send_event(&output, &status).await {
            return;
        }
        if !still_active {
            return;
        }
        loop {
            tokio::select! {
                _ = task_token.cancelled() => break,
                event = events.recv() => match event {
                    Ok(event) => {
                        if event.conversation_id() != conversation {
                            continue;
                        }
                        if !send_event(&output, &event).await {
                            break;
                        }
                    }
                    Err(tokio::sync::broadcast::error::RecvError::Lagged(_)) => continue,
                    Err(tokio::sync::broadcast::error::RecvError::Closed) => break,
                },
            }
        }
    });
    subscriptions.replace(conversation_id.to_string(), token);
    json!({
        "type": "grok_subscribe",
        "data": { "conversationId": conversation_id },
    })
}

pub fn unsubscribe(request: &Value, subscriptions: &Subscriptions) -> Value {
    let conversation_id = match required_str(request, "conversationId") {
        Ok(value) => value,
        Err(error) => return error,
    };
    let removed = subscriptions.remove(conversation_id);
    json!({
        "type": "grok_unsubscribe",
        "data": { "conversationId": conversation_id, "removed": removed },
    })
}

fn registry(service: &ControlService) -> Option<&TransportRegistry> {
    service.transport_registry()
}

async fn send_event(output: &mpsc::Sender<String>, event: &LiveEvent) -> bool {
    let Ok(message) = serde_json::to_string(&json!({
        "type": "grok_update",
        "data": event,
    })) else {
        return true;
    };
    output.send(message).await.is_ok()
}

fn required_str<'a>(request: &'a Value, key: &str) -> Result<&'a str, Value> {
    request
        .get("data")
        .and_then(|data| data.get(key))
        .and_then(Value::as_str)
        .filter(|value| !value.is_empty())
        .ok_or_else(|| error_value(&format!("{key} is required")))
}

fn short_id(conversation_id: &str) -> String {
    let short = conversation_id.chars().take(8).collect::<String>();
    if short.is_empty() {
        "Cursor".into()
    } else {
        short
    }
}

fn unavailable() -> Value {
    error_value("Cursor transport registry is unavailable")
}

fn error_value(error: &(impl std::fmt::Display + ?Sized)) -> Value {
    json!({ "type": "error", "data": error.to_string() })
}
