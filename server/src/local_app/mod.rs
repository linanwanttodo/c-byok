//! Exposes the local desktop application integration.
mod account;
mod agent_tls;
mod ca;
pub(crate) mod composer_state;
pub mod cursor_patch;
pub(crate) mod model_cache;
mod process;
mod proxy;
mod settings;
mod state_db;
pub mod version_keeper;

use std::{
    net::SocketAddr,
    path::PathBuf,
    sync::{
        atomic::{AtomicBool, Ordering},
        Arc,
    },
    time::Duration,
};

use parking_lot::RwLock;
use serde::{Deserialize, Serialize};
use tokio::sync::Mutex;

use crate::{
    store::{Store, TabMode, TabSettings},
    Error, Result,
};

use self::{agent_tls::AgentEndpoint, ca::CaManager, proxy::ProxyRuntime};

pub(crate) fn proxy_host_allowed(host: &str) -> bool {
    proxy::is_cursor_host(host)
}

pub(crate) fn request_uses_local_cursor_token(headers: &axum::http::HeaderMap) -> bool {
    headers
        .get(axum::http::header::AUTHORIZATION)
        .and_then(|value| value.to_str().ok())
        .is_some_and(account::is_local_cursor_authorization)
}

pub(crate) fn request_cursor_subject(headers: &axum::http::HeaderMap) -> Option<String> {
    headers
        .get(axum::http::header::AUTHORIZATION)
        .and_then(|value| value.to_str().ok())
        .and_then(account::cursor_subject)
}

/// Resolves Cursor's global `state.vscdb` for read-only diagnostics evidence.
pub(crate) fn cursor_state_db_path() -> Result<PathBuf> {
    account::state_db_path()
}

#[cfg(test)]
pub(crate) fn local_cursor_authorization() -> String {
    format!("Bearer {}", account::local_token().unwrap())
}

#[derive(Clone, Debug, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum CaState {
    Missing,
    Untrusted,
    Ready,
    Invalid,
}

#[derive(Clone, Debug, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum IntegrationState {
    Disabled,
    Enabled,
    Degraded,
}

#[derive(Clone, Debug, Serialize)]
pub struct CursorHarnessStatus {
    pub platform: &'static str,
    pub ca: CaState,
    pub configured_models: usize,
    pub enabled_models: usize,
    pub integration: IntegrationState,
    pub settings_applied: bool,
    pub proxy_url: Option<String>,
    pub ca_install_command: Option<String>,
}

#[derive(Clone, Copy, Debug, Deserialize)]
pub struct SetEnabled {
    pub enabled: bool,
}

#[derive(Clone)]
pub struct CursorHarness {
    inner: Arc<Inner>,
}

struct Inner {
    store: Store,
    manage_cursor: bool,
    ca: CaManager,
    ca_initialization: Mutex<()>,
    backend_addr: RwLock<Option<SocketAddr>>,
    agent_router: RwLock<Option<axum::Router>>,
    tab_mode: Arc<RwLock<TabMode>>,
    proxy: Mutex<ProxyRuntime>,
    agent: Mutex<Option<AgentEndpoint>>,
    supervisor_started: AtomicBool,
    /// Serializes stop/sync/launch sequences from the UI and the explicit
    /// restart action.
    cursor_control: Mutex<()>,
}

impl CursorHarness {
    pub fn new(store: Store, manage_cursor: bool) -> Result<Self> {
        Ok(Self {
            inner: Arc::new(Inner {
                store,
                manage_cursor,
                ca: CaManager::managed()?,
                ca_initialization: Mutex::new(()),
                backend_addr: RwLock::new(None),
                agent_router: RwLock::new(None),
                tab_mode: Arc::new(RwLock::new(TabMode::default())),
                proxy: Mutex::new(ProxyRuntime::default()),
                agent: Mutex::new(None),
                supervisor_started: AtomicBool::new(false),
                cursor_control: Mutex::new(()),
            }),
        })
    }

    pub fn set_backend_addr(&self, addr: SocketAddr) {
        *self.inner.backend_addr.write() = Some(addr);
    }

    /// Sets the routes served on Cursor's own HTTP/2 agent connection.
    pub fn set_agent_router(&self, router: axum::Router) {
        *self.inner.agent_router.write() = Some(router);
    }

    pub async fn proxy_port(&self) -> Option<u16> {
        self.inner.proxy.lock().await.port()
    }

    async fn live_proxy_url(&self) -> Option<String> {
        self.inner.proxy.lock().await.url()
    }

    fn backend_url(&self) -> Option<String> {
        self.inner
            .backend_addr
            .read()
            .map(|address| format!("http://{address}"))
    }

    /// Starts one background loop that revives a dead local proxy and repairs
    /// Cursor's `http.proxy` if it drifts while takeover is enabled. The loop
    /// is a no-op while takeover is disabled. It never restarts Cursor: the
    /// takeover works through the HTTP proxy, so a running Cursor keeps its
    /// windows and its own launch path.
    fn ensure_supervisor(&self) {
        if !self.inner.manage_cursor {
            return;
        }
        if self.inner.supervisor_started.swap(true, Ordering::AcqRel) {
            return;
        }
        let harness = self.clone();
        tracing::info!("Cursor proxy supervisor started");
        tokio::spawn(async move {
            let mut interval = tokio::time::interval(Duration::from_secs(5));
            interval.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Delay);
            loop {
                interval.tick().await;
                if let Err(error) = harness.supervise_once().await {
                    tracing::warn!(%error, "failed to supervise Cursor proxy");
                }
            }
        });
    }

    async fn supervise_once(&self) -> Result<()> {
        if !self.inner.manage_cursor || !self.inner.store.cursor_takeover_enabled().await? {
            return Ok(());
        }
        if !matches!(self.inner.ca.state()?, CaState::Ready) {
            return Ok(());
        }
        let (running, proxy_url) = {
            let proxy = self.inner.proxy.lock().await;
            (proxy.running(), proxy.url())
        };
        if !running {
            if !self.inner.store.cursor_takeover_enabled().await? {
                return Ok(());
            }
            tracing::warn!("local Cursor proxy stopped unexpectedly; restarting it");
            self.ensure_proxy().await?;
            return Ok(());
        }
        if let Some(proxy_url) = proxy_url {
            if !settings::settings_match(&proxy_url)? {
                // Serialize with `disable()` (which stops and clears settings
                // under the same proxy lock) and re-check the takeover state
                // under the lock before writing.
                let proxy = self.inner.proxy.lock().await;
                if !self.inner.store.cursor_takeover_enabled().await? {
                    return Ok(());
                }
                let Some(live_url) = proxy.url() else {
                    return Ok(());
                };
                if settings::settings_match(&live_url)? {
                    return Ok(());
                }
                tracing::warn!(
                    proxy_url = live_url,
                    "Cursor proxy settings drifted; restoring the local proxy"
                );
                apply_cursor_configuration(&live_url).await?;
            }
        }
        Ok(())
    }

    pub async fn cleanup_stale_settings(&self) -> Result<()> {
        if !self.inner.manage_cursor {
            return Ok(());
        }
        // When takeover is enabled, keep the managed proxy settings: `restore`
        // rewrites them with the live port on every start. Clearing them first
        // leaves Cursor without a proxy if the UI never loads (e.g. a dev-server
        // startup race).
        if self.inner.store.cursor_takeover_enabled().await?
            && matches!(self.inner.ca.state()?, CaState::Ready)
        {
            return Ok(());
        }
        settings::clear_stale_managed_settings()
    }

    /// Restores an already-enabled takeover at process startup without
    /// terminating Cursor. The UI path (`status` -> `enable`) may optionally
    /// terminate Cursor so new settings take effect sooner; startup must not.
    ///
    /// 服务启动时恢复 Cursor 接管，镜像 status() 的自愈逻辑：
    /// 静默自启动路径上没有 GUI 轮询状态，必须在这里主动 enable。
    pub async fn auto_restore(&self) -> Result<()> {
        if !self.inner.manage_cursor {
            return Ok(());
        }
        if !self.inner.store.cursor_takeover_enabled().await? {
            return Ok(());
        }
        if !matches!(self.inner.ca.state()?, CaState::Ready) {
            tracing::info!("Cursor takeover is enabled but the local CA is not ready");
            return Ok(());
        }
        let previous_proxy_url = settings::proxy_url().unwrap_or(None);
        self.ensure_proxy().await?;
        self.ensure_supervisor();
        let proxy_url = self.live_proxy_url().await;
        let proxy_changed =
            proxy_url.is_some() && previous_proxy_url.as_deref() != proxy_url.as_deref();
        if let Err(error) = self.sync_model_cache().await {
            tracing::warn!(%error, "failed to sync Cursor model cache at startup");
        }
        if let Some(service_url) = self.backend_url() {
            if let Err(error) = process::install_launcher_override(&service_url).await {
                tracing::warn!(%error, "failed to install the Cursor launcher override");
            }
            // Cursor rewrites argv.json on exit. Without the argument the
            // renderer patch injects undefined and every Agent run falls back
            // to the official backend.
            if cursor_patch::status().applied {
                if let Err(error) = cursor_patch::write_argv_entry(&service_url) {
                    tracing::warn!(%error, "failed to persist the Cursor backend argument");
                }
            }
        }
        let service_url = self.backend_url();
        let proxy_port = self.proxy_port().await;
        tracing::info!(
            proxy_port,
            service_url = service_url.as_deref(),
            proxy_changed,
            "restored Cursor takeover at startup"
        );
        Ok(())
    }

    /// Mirrors configured models into Cursor's persisted catalog. The
    /// agent-host module may overwrite the official catalog directly, so this
    /// is re-applied at startup and after model changes.
    pub async fn sync_model_cache(&self) -> Result<()> {
        if !self.inner.manage_cursor {
            return Ok(());
        }
        if !self.inner.store.cursor_takeover_enabled().await? {
            return Ok(());
        }
        let service_url = self.backend_url();
        let result = model_cache::sync_with(&self.inner.store, service_url.as_deref()).await;
        match result {
            Ok(_) => Ok(()),
            Err(error) => {
                let cursor_running = process::cursor_running().await.unwrap_or(false);
                crate::diagnostics::capture_sync_error(&error, true, cursor_running);
                Err(error)
            }
        }
    }

    pub async fn status(&self) -> Result<CursorHarnessStatus> {
        let models = self.inner.store.models().await?;
        let configured_models = models.len();
        let enabled_models = configured_models;
        let ca = if self.inner.manage_cursor {
            self.inner.ca.state()?
        } else {
            CaState::Missing
        };
        if self.inner.manage_cursor
            && self.inner.store.cursor_takeover_enabled().await?
            && matches!(ca, CaState::Ready)
            && self.inner.backend_addr.read().is_some()
        {
            self.enable().await?;
            self.ensure_supervisor();
        }
        let proxy = self.inner.proxy.lock().await;
        let proxy_url = proxy.url();
        let settings_applied = proxy_url
            .as_deref()
            .map(settings::settings_match)
            .transpose()?
            .unwrap_or(false);
        let integration = match (proxy.running(), settings_applied) {
            (false, false) => IntegrationState::Disabled,
            (true, true) => IntegrationState::Enabled,
            _ => IntegrationState::Degraded,
        };
        Ok(CursorHarnessStatus {
            platform: std::env::consts::OS,
            ca,
            configured_models,
            enabled_models,
            integration,
            settings_applied,
            proxy_url,
            ca_install_command: if self.inner.manage_cursor {
                self.inner.ca.install_command()
            } else {
                None
            },
        })
    }

    pub async fn initialize_ca(&self) -> Result<CursorHarnessStatus> {
        if !self.inner.manage_cursor {
            return Err(Error::Config(
                "Cursor takeover is managed by the desktop app".into(),
            ));
        }
        let _initialization = self.inner.ca_initialization.lock().await;
        let manager = self.inner.ca.clone();
        tokio::task::spawn_blocking(move || manager.initialize_local())
            .await
            .map_err(|error| Error::Store(format!("CA initialization task failed: {error}")))??;
        self.status().await
    }

    pub async fn set_enabled(&self, enabled: bool) -> Result<CursorHarnessStatus> {
        if !self.inner.manage_cursor {
            return Err(Error::Config(
                "Cursor takeover is managed by the desktop app".into(),
            ));
        }
        if enabled {
            self.inner.store.set_cursor_takeover_enabled(true).await?;
            self.enable().await?;
            self.ensure_supervisor();
            if let Err(error) = self.sync_model_cache().await {
                tracing::warn!(%error, "failed to sync Cursor model cache before restart");
            }
            if let Err(error) = self.restart_cursor().await {
                tracing::warn!(%error, "failed to restart Cursor with the local backend");
            }
            if let Some(service_url) = self.backend_url() {
                if let Err(error) = process::install_launcher_override(&service_url).await {
                    tracing::warn!(%error, "failed to install the Cursor launcher override");
                }
            }
        } else {
            self.inner.store.set_cursor_takeover_enabled(false).await?;
            if let Err(error) = process::remove_launcher_override().await {
                tracing::warn!(%error, "failed to remove the Cursor launcher override");
            }
            // Cursor caches the listener as its agent URL and only refetches
            // server config every few minutes; a restart drops it now.
            if self.disable().await? {
                if let Err(error) = process::terminate_cursor().await {
                    tracing::warn!(%error, "could not terminate Cursor after disabling takeover");
                }
            }
        }
        self.status().await
    }

    /// Restarts Cursor with `--test-backend-url` pointing at this service.
    /// Cursor's extension-host transport bypasses `http.proxy`; this is the
    /// supported way to keep Agent Run/Bidi on the local HTTP/1.1 endpoint.
    pub async fn restart_cursor(&self) -> Result<()> {
        if !self.inner.manage_cursor {
            return Err(Error::Config(
                "Cursor takeover is managed by the desktop app".into(),
            ));
        }
        if !self.inner.store.cursor_takeover_enabled().await? {
            return Err(Error::Config("Cursor takeover is not enabled".into()));
        }
        let service_url = self
            .backend_url()
            .ok_or_else(|| Error::Config("desktop management server is not ready".into()))?;
        let _control = self.inner.cursor_control.lock().await;
        // Cursor must be stopped before patching applicationUser; otherwise its
        // in-memory state overwrites the sync and resets model visibility.
        if let Err(error) = process::stop_cursor().await {
            crate::diagnostics::capture_process_error("stop_cursor", &error);
            return Err(error);
        }
        if let Err(error) = self.sync_model_cache().await {
            tracing::warn!(%error, "failed to sync Cursor model cache before restart");
        }
        if let Err(error) = process::launch_cursor_with_backend(&service_url).await {
            crate::diagnostics::capture_process_error("launch_cursor", &error);
            return Err(error);
        }
        self.record_cursor_version().await;
        Ok(())
    }

    async fn record_cursor_version(&self) {
        match process::cursor_version().await {
            Ok(Some(version)) => {
                if let Err(error) = self.inner.store.set_cursor_version(&version).await {
                    tracing::warn!(%error, "failed to persist Cursor version");
                }
            }
            Ok(None) => {}
            Err(error) => tracing::warn!(%error, "failed to read Cursor version"),
        }
    }

    pub async fn set_tab_settings(&self, settings: TabSettings) -> Result<TabSettings> {
        let saved = self.inner.store.set_tab_settings(settings).await?;
        *self.inner.tab_mode.write() = saved.mode;
        Ok(saved)
    }

    async fn enable(&self) -> Result<()> {
        self.ensure_proxy().await
    }

    async fn ensure_proxy(&self) -> Result<()> {
        if !self.inner.store.cursor_takeover_enabled().await? {
            return Err(Error::Config("Cursor takeover is not enabled".into()));
        }
        if !matches!(self.inner.ca.state()?, CaState::Ready) {
            return Err(Error::Config(
                "initialize and trust the CA before enabling Cursor".into(),
            ));
        }
        let backend_addr = self
            .inner
            .backend_addr
            .read()
            .ok_or_else(|| Error::Config("desktop management server is not ready".into()))?;
        let mut proxy = self.inner.proxy.lock().await;
        // `disable()` flips the takeover flag before taking this lock. Re-check
        // under the lock so a supervisor tick that raced with disable cannot
        // start a proxy after takeover was turned off.
        if !self.inner.store.cursor_takeover_enabled().await? {
            return Err(Error::Config("Cursor takeover is not enabled".into()));
        }
        if proxy.running() {
            if let Some(url) = proxy.url() {
                apply_cursor_configuration(&url).await?;
            }
            drop(proxy);
            self.start_agent_listener().await;
            return Ok(());
        }
        let ca = self.inner.ca.load()?;
        let requested_port = self.inner.store.port_settings().await?.proxy_port;
        *self.inner.tab_mode.write() = self.inner.store.tab_settings().await?.mode;
        let (url, actual_port) = proxy
            .start(
                backend_addr,
                ca,
                requested_port,
                self.inner.tab_mode.clone(),
            )
            .await?;
        if let Err(error) = self.inner.store.set_proxy_port(actual_port).await {
            proxy.stop().await;
            return Err(error);
        }
        if let Err(error) = apply_cursor_configuration(&url).await {
            proxy.stop().await;
            return Err(error);
        }
        drop(proxy);
        self.start_agent_listener().await;
        Ok(())
    }

    /// Starts the HTTP/2 agent listener Cursor connects to directly. Server
    /// config advertises its origin only while it runs.
    async fn start_agent_listener(&self) {
        let mut agent = self.inner.agent.lock().await;
        if agent.as_ref().is_some_and(AgentEndpoint::running) {
            return;
        }
        // Re-check under the lock so a concurrent disable cannot be undone.
        match self.inner.store.cursor_takeover_enabled().await {
            Ok(true) => {}
            Ok(false) => return,
            Err(error) => {
                tracing::warn!(%error, "HTTP/2 agent listener skipped; takeover state unreadable");
                return;
            }
        }
        let Some(router) = self.inner.agent_router.read().clone() else {
            tracing::warn!("HTTP/2 agent listener skipped; agent routes are not ready");
            return;
        };
        let ca = match self.inner.ca.load() {
            Ok(ca) => ca,
            Err(error) => {
                tracing::warn!(%error, "HTTP/2 agent listener skipped; CA is not loaded");
                return;
            }
        };
        match agent_tls::start(ca, router).await {
            Ok(endpoint) => *agent = Some(endpoint),
            Err(error) => tracing::warn!(%error, "HTTP/2 agent listener did not start"),
        }
    }

    /// Returns whether a running agent listener was stopped.
    pub async fn disable(&self) -> Result<bool> {
        if !self.inner.manage_cursor {
            return Ok(false);
        }
        // Holding the lock keeps a concurrent enable from starting a listener
        // whose origin this stop would then clear.
        let mut agent = self.inner.agent.lock().await;
        let stopped = agent.take();
        let was_running = stopped.as_ref().is_some_and(AgentEndpoint::running);
        if let Some(endpoint) = stopped {
            endpoint.stop().await;
        }
        drop(agent);
        // Keep the proxy lock while stopping and clearing settings so a
        // concurrent supervisor tick cannot write the proxy settings after
        // takeover was disabled.
        let mut proxy = self.inner.proxy.lock().await;
        proxy.stop().await;
        settings::clear_proxy_settings()?;
        Ok(was_running)
    }
}

async fn apply_cursor_configuration(proxy_url: &str) -> Result<()> {
    account::inject_if_missing().await?;
    settings::write_proxy_settings(proxy_url)
}

#[cfg(test)]
mod tests {
    use super::{CaState, CursorHarness, IntegrationState};

    async fn standalone_harness() -> (tempfile::TempDir, CursorHarness) {
        let directory = tempfile::tempdir().unwrap();
        let url = format!("sqlite://{}", directory.path().join("test.db").display());
        let store = crate::store::Store::connect(&url).await.unwrap();
        let harness = CursorHarness::new(store, false).unwrap();
        (directory, harness)
    }

    #[tokio::test]
    async fn standalone_harness_cannot_disable_takeover() {
        let (_directory, harness) = standalone_harness().await;
        harness.set_backend_addr("127.0.0.1:43210".parse().unwrap());

        harness.auto_restore().await.unwrap();
        harness.cleanup_stale_settings().await.unwrap();
        harness.sync_model_cache().await.unwrap();
        assert!(!harness.disable().await.unwrap());

        let status = harness.status().await.unwrap();
        assert!(matches!(status.integration, IntegrationState::Disabled));
        assert!(matches!(
            status.ca,
            CaState::Missing | CaState::Untrusted | CaState::Invalid | CaState::Ready
        ));
        assert_eq!(status.proxy_url, None);
    }

    #[tokio::test]
    async fn standalone_management_calls_are_rejected_without_state_changes() {
        let (_directory, harness) = standalone_harness().await;
        harness.set_backend_addr("127.0.0.1:43210".parse().unwrap());

        assert!(harness.initialize_ca().await.is_err());
        assert!(harness.set_enabled(true).await.is_err());
        assert!(harness.set_enabled(false).await.is_err());
        assert!(harness.restart_cursor().await.is_err());
        assert_eq!(harness.proxy_port().await, None);
    }
}
