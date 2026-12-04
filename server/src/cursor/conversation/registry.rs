//! Maps conversation IDs to active conversation runtimes.

use std::{
    collections::HashMap,
    sync::Arc,
    time::{SystemTime, UNIX_EPOCH},
};

use tokio::sync::{mpsc, oneshot, Mutex, Notify};

use crate::{
    cursor::{
        live::{LiveEvent, LiveHub},
        prompting::PromptCompiler,
        tools::subagent_models::SubagentModelRegistry,
        transport::TransportHandle,
    },
    model::{ConversationId, RunId},
    provider::Provider,
    run::{CommandResult, RunHandle, RunPhase},
    search::WebCache,
    store::Store,
    Error, Result,
};

use super::{CompiledMessages, MessageDelivery, PendingMessages, TransportCommand};

#[derive(Clone)]
pub struct ConversationRegistry {
    inner: Arc<RegistryInner>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ActiveConversation {
    pub conversation_id: String,
    pub run_id: String,
    pub request_id: String,
    pub started_at_ms: i64,
    pub last_activity_ms: i64,
}

#[derive(Clone)]
pub(crate) struct ConversationDependencies {
    pub store: Store,
    pub provider: Arc<dyn Provider>,
    pub compiler: PromptCompiler,
    pub web_cache: WebCache,
    /// 本地 rules 服务的 md 存储目录;编译请求上下文时合并其中的规则。
    pub local_rules_dir: Option<std::path::PathBuf>,
    /// Task call id -> parent-selected subagent model variant.
    pub subagent_models: SubagentModelRegistry,
    /// Each conversation's latest Auto-review request data.
    pub auto_review_states: crate::cursor::tools::auto_review::AutoReviewStates,
}

struct RegistryInner {
    current: Mutex<HashMap<ConversationId, ActiveRun>>,
    pending: Mutex<HashMap<ConversationId, PendingMessages>>,
    changed: Notify,
    live: LiveHub,
    pub dependencies: ConversationDependencies,
}

#[derive(Clone)]
struct ActiveRun {
    run_id: RunId,
    handle: RunHandle,
    transport: TransportHandle,
    started_at_ms: i64,
}

impl ConversationRegistry {
    pub fn new(
        store: Store,
        provider: Arc<dyn Provider>,
        compiler: PromptCompiler,
        web_cache: WebCache,
        local_rules_dir: Option<std::path::PathBuf>,
        live: LiveHub,
    ) -> Self {
        Self {
            inner: Arc::new(RegistryInner {
                current: Mutex::new(HashMap::new()),
                pending: Mutex::new(HashMap::new()),
                changed: Notify::new(),
                live,
                dependencies: ConversationDependencies {
                    store,
                    provider,
                    compiler,
                    web_cache,
                    local_rules_dir,
                    subagent_models: SubagentModelRegistry::default(),
                    auto_review_states: Default::default(),
                },
            }),
        }
    }

    pub(crate) fn dependencies(&self) -> &ConversationDependencies {
        &self.inner.dependencies
    }

    pub(crate) fn bind_transport(
        &self,
        handle: TransportHandle,
        receiver: mpsc::Receiver<TransportCommand>,
    ) {
        super::ConversationRuntime::spawn(self.clone(), handle, receiver);
    }

    pub(crate) async fn activate(
        &self,
        conversation_id: ConversationId,
        run_id: RunId,
        handle: RunHandle,
        transport: TransportHandle,
    ) {
        let previous = self.inner.current.lock().await.insert(
            conversation_id.clone(),
            ActiveRun {
                run_id: run_id.clone(),
                handle,
                transport,
                started_at_ms: now_ms(),
            },
        );
        if let Some(previous) = previous.filter(|previous| previous.run_id != run_id) {
            previous.handle.cancel();
        }
        self.inner.live.publish(LiveEvent::RunStatus {
            conversation_id: conversation_id.as_str().into(),
            status: "active",
        });
    }

    pub async fn active(&self) -> Vec<ActiveConversation> {
        let current = self.inner.current.lock().await;
        let mut active = current
            .iter()
            // 子代理有独立的 conversationId 和 transport，不能出现在手机的活动会话列表里。
            .filter(|(_, run)| run.transport.parent().is_none())
            .map(|(conversation_id, run)| ActiveConversation {
                conversation_id: conversation_id.as_str().into(),
                run_id: run.run_id.as_str().into(),
                request_id: run.transport.request_id().into(),
                started_at_ms: run.started_at_ms,
                last_activity_ms: run.transport.last_activity_ms().max(run.started_at_ms),
            })
            .collect::<Vec<_>>();
        active.sort_by_key(|run| std::cmp::Reverse(run.last_activity_ms));
        active
    }

    pub async fn send_user_message(&self, conversation_id: &str, text: &str) -> Result<String> {
        let text = text.trim();
        if text.is_empty() {
            return Err(Error::Protocol("Cursor user message text is empty".into()));
        }
        let conversation_id = ConversationId::new(conversation_id);
        let active = self
            .inner
            .current
            .lock()
            .await
            .get(&conversation_id)
            .cloned()
            .ok_or_else(|| {
                Error::Protocol(format!(
                    "Cursor conversation {} is not active",
                    conversation_id.as_str()
                ))
            })?;
        if active.handle.phase() != RunPhase::Running {
            return Err(Error::Protocol(format!(
                "Cursor run {} has ended and cannot accept messages",
                active.run_id.as_str()
            )));
        }
        let message_id = format!("mobile:{}", uuid::Uuid::new_v4().simple());
        let (reply, response) = oneshot::channel();
        active
            .transport
            .command(TransportCommand::InjectUserMessage {
                text: text.into(),
                message_id: message_id.clone(),
                reply,
            })
            .await?;
        response.await.map_err(|_| {
            Error::Protocol("Cursor conversation stopped accepting user messages".into())
        })??;
        Ok(message_id)
    }

    pub async fn deliver(
        &self,
        conversation_id: &ConversationId,
        compiled: CompiledMessages,
    ) -> CommandResult {
        if compiled.delivery == MessageDelivery::Ignore {
            return CommandResult::Applied;
        }
        let active = self
            .inner
            .current
            .lock()
            .await
            .get(conversation_id)
            .cloned();
        let Some(active) = active else {
            self.inner
                .pending
                .lock()
                .await
                .entry(conversation_id.clone())
                .or_default()
                .push(compiled);
            return CommandResult::RunEnded;
        };
        if compiled
            .target_run_id
            .as_ref()
            .is_some_and(|target| target != &active.run_id)
        {
            return CommandResult::StaleTarget;
        }
        let pending = compiled.clone();
        let result = match compiled.delivery {
            MessageDelivery::Ignore => CommandResult::Applied,
            MessageDelivery::InsertMessages => {
                active
                    .handle
                    .insert_messages(compiled.event_id, compiled.messages)
                    .await
            }
            MessageDelivery::BreakMessages => {
                active
                    .handle
                    .break_messages(compiled.event_id, compiled.messages)
                    .await
            }
        };
        if matches!(result, CommandResult::RunClosing | CommandResult::RunEnded) {
            self.inner
                .pending
                .lock()
                .await
                .entry(conversation_id.clone())
                .or_default()
                .push(pending);
        }
        result
    }

    pub(crate) async fn release(&self, conversation_id: &ConversationId, run_id: &RunId) {
        let mut current = self.inner.current.lock().await;
        if current
            .get(conversation_id)
            .is_some_and(|run| &run.run_id == run_id)
        {
            current.remove(conversation_id);
            self.inner.changed.notify_waiters();
            self.inner.live.publish(LiveEvent::RunStatus {
                conversation_id: conversation_id.as_str().into(),
                status: "ended",
            });
        }
    }

    pub(crate) async fn wait_until_idle(&self, conversation_id: &ConversationId) {
        loop {
            let changed = self.inner.changed.notified();
            tokio::pin!(changed);
            changed.as_mut().enable();
            if !self
                .inner
                .current
                .lock()
                .await
                .contains_key(conversation_id)
            {
                return;
            }
            changed.await;
        }
    }

    pub(crate) async fn take_pending(
        &self,
        conversation_id: &ConversationId,
    ) -> Vec<CompiledMessages> {
        self.inner
            .pending
            .lock()
            .await
            .remove(conversation_id)
            .map(|mut pending| pending.drain().collect())
            .unwrap_or_default()
    }

    pub async fn shutdown(&self) {
        let current = std::mem::take(&mut *self.inner.current.lock().await);
        for active in current.into_values() {
            active.handle.cancel();
        }
    }
}

fn now_ms() -> i64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|duration| duration.as_millis().min(i64::MAX as u128) as i64)
        .unwrap_or_default()
}
