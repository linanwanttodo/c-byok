# cursor-byok 迁移真实性独立审计（AtomCode）

- 审计时间：2026-12-02
- 审计性质：**只读**。未修改任何代码，未执行任何 git 写操作
- 目标仓库：`/home/lin/All_projects/GithubProjects/cursor-byok`
- 锚定快照：`HEAD = 7bc7ba5`，相对 `origin/main` **ahead 33**；工作区改动文件数在审计期间由 **82 → 119** 持续增长（`git status --porcelain`，说明仍在被并发开发）
- 判定方法：不看文件名、不看 commit message，只看「目标仓库的真实调用路径」。每条结论给 `文件:行号`，追到函数体与调用方

---

## 0. 审计期间目标仓库被并发修改（必须先读）

本次审计执行过程中，目标工作区**仍在被修改**，有两个文件是在审计中途出现的：

| 时间 | 文件 | 状态 | 影响 |
|---|---|---|---|
| 00:58 | `server/src/api/cursor/run_http2.rs` | 新出现（`??` 未跟踪，15131 字节） | PR 493 |
| 00:59 | `server/src/local_app/agent_tls.rs` | 新出现（`??` 未跟踪，7667 字节） | PR 493 |

同时被改但已跟踪：`server/src/local_app/mod.rs`、`server/src/app.rs`、`server/src/api/cursor/mod.rs`、`server/src/cursor/services/server_config.rs`、`server/src/network.rs`。

**后果**：我在审计最早期（写 493 结论前）执行 `ls server/src/local_app/` 时这两个文件**不存在**，`grep agent_tls\|run_http2\|agent_url_config` 返回 0 命中；到审计中途它们出现且接线完整。因此：

> **PR 493 的结论随时间改变：审计开始时 = MISSING，审计结束时 = MOVED（在我的审计窗口内被并发实现）。** 本报告按「审计结束时」的快照给结论，并在表中明确标注。

同理，仓库内既有的 `FORK-AUDIT-REPORT.md`（同日，更早）有多处结论已因并发修改而过时（见 §6）。**不要把那份报告的结论直接引用到当前代码上。**

验证：这批发并发代码 `cargo check -p cursor-server` **通过**（`Finished dev profile in 1m 11s`，仅 2 个 dead_code 警告）。

---

## 1. 总评

**不是空壳，但存在明确的「半空壳」与成块功能缺失。真实完成度：fork 行为 ≈ 80%，48 个 open PR ≈ 60%（MOVED 19 / PARTIAL 16 / MISSING 13）。**

三条硬结论：

1. **主执行路径全部接通，没有「函数存在无人调用」的整条空壳。** 我用调用点而非文件存在性验证了 20 条高价值链路：推理（Bidi/RunSSE/RunInference）、Goal、Review、压缩、目录、规则/技能注入、更新，全部在 `server/src/api/cursor/handlers.rs` 的真实路由上可达。`cargo test -p cursor-server` **全绿通过**（含 `tool_round` 21 项、`goal`、`compaction`、`prefix_stability` 等）。
2. **但存在 7 类「半空壳」**——名字比覆盖面大、设置只有内存没有持久化、注释与实现相反、测试只断言部分值、编译期 dead_code。清单见 §5。
3. **最大缺口是成块的整特性缺失**，且高度集中在两类：**所有内置插件本体**（`server/plugins/build-in/*` 整个目录不存在）与 **Auto-review / 模型别名 / App API / 俄语** 四个整功能。

**必须纠正三个已知背景的判断**（我逐行复核，结论与既有报告不同）：

| 已知说法 | 实测结论 | 证据 |
|---|---|---|
| `34bc871` 的 gate 值已修复 | **成立**，但仍有一个 gate 名待核 | `analytics.rs:16` `AGENT_RETRIES_GATE = "nal_agent_retries"`、`:33,37` 两个 gate、`:149-164` 写入、`:254-261` 值级断言 |
| Auto 已改为 `GetDefaultModel` 解析 | **成立** | `model_catalog.rs:401`、`:394-436` `resolved_default_model` → `store.default_model_id()` |
| PR 493 的 `agent_tls` 尚未移植 | **已过时**：审计窗口内被并发移植完成 | `local_app/agent_tls.rs:47,55`、`api/cursor/run_http2.rs`、`server_config.rs:20,25,42,62,67`、`network.rs:85`、`app.rs:85`、`Cargo.toml:40,53` |

---

## 2. ApexGP（89 commits，merge-base `31e9f5c`）

来源 fork 在子代理沙箱之外，无法 `git show`；commit 清单取自本地 `git log`（权威），**目标侧每条均以符号 + 调用点复核**。

### 计数

| 状态 | 条数 | 说明 |
|---|---|---|
| MOVED | 55 | 含全部核心行为 commit |
| PARTIAL | 3 | `6b2e2b1`、`781efc7`、`5ac453d` |
| MISSING | 28 | 4 条主链路行为 + 24 条应用内 diagnostics |
| SKIPPED | 3 | 版本号/许可证/CI 触发（均有理由） |

### PARTIAL / MISSING 明细

| commit | 主题 | 状态 | 证据 | 缺口（精确到函数 / 符号） |
|---|---|---|---|---|
| `6b2e2b1` | 启用 MCP meta tool gates | **PARTIAL** | `analytics.rs:19-21` 定义两个 gate、`:139-150` 并入启用列表、`:255` 断言值 | **fork 的另一半在 `local_app/model_cache.rs` 里完全不存在**：grep `patch_statsig_bootstrap\|set_gate\|statsig_key`（该文件内）→ 0 命中。Cursor 冷启动先读 `workbench.experiments.statsigBootstrap` 缓存，故新 gate 在首次会话可能仍是旧值 → 属「写了但客户端先读到旧缓存」 |
| `781efc7` | 持久化模型可见性 + 修 action 布局 | **PARTIAL** | 服务端侧更强：`local_app/model_cache.rs:7-9,131-134` 从不改写可见性 + 测试 `:386-426` | ①`cursorByokHiddenModelIds` 键**全仓 0 命中**，fork 的「镜像 + 重新启用时清除」语义不存在；②UI 半部缺失：`features/models/CursorSettings.module.scss:227-231` 仍 `flex-wrap: nowrap`，按钮不换行 |
| `5ac453d` | 简化 BYOK 面（删 `/byok/v1`、删插件页、`*.cursorapi.com` 走本地） | **PARTIAL** | `local_app/proxy.rs:208-211` `is_cursor_host` 只认 `*.cursor.sh` + 测试 `:328-349` | 外部 API **被有意保留**（`api/byok/mod.rs:41-44` + `tests/external_api.rs`）；插件管理页**保留**（`features/plugins/PluginManagementPage.tsx`）；`*.cursorapi.com` 未被本地接管 |
| `1567c33`/`39c41bf` | 恢复被中断的历史与泄漏事务 | **MISSING** | `checkpoint/messages/decode.rs:149-158` 仍只支持 `mimeType`+base64 单形态；`:188-192` 仍对多 reasoning signature 直接报错 | `merge_replay_state`/`sniff_image_mime`/`decode_image_bytes`/opaque replay-state 合并全部不存在 |
| `3e11b65`/`4df8295` | 优雅退出超时后强制终止 + 僵尸进程判定 | **MISSING** | `local_app/process.rs:39-42`（terminate + 10s 等待，超时**直接 Err**）、`:311-321`、`:337-341`（`pgrep` 判活，僵尸算活） | `CURSOR_FORCE_EXIT_TIMEOUT`、`terminate_platform_cursor_forcefully`、`pid_is_live`（/proc `Z` 判定）全缺 |
| diagnostics 23 条 | 应用内故障采集/脱敏/报告 | **MISSING** | `server/src/` 无 `diagnostics` 目录；`features/` 只有 `calls|home|models|plugins|settings|tutorial`；grep `capture_process_error\|failure_report\|fn redact` → 0 | 采集、脱敏、报告存储去重、issue 渲染、桌面面板全缺 |
| diagnostics 上传中继/issue 模板/release 致谢 | SKIPPED | `f1ebdb3`/`0a5a648`/`1607f82`/`36571ac`/`2ca0020` 等 | fork 发布基建（目标无 relay、无 `.github/ISSUE_TEMPLATE`） | 理由成立 |
| `e47a152`/`cd07a3d`/`a099947`/`24761ca`/`d62a20b` | LICENSE 版权名 / 版本号 bump / CI 触发 | SKIPPED | 目标版本独立：`tauri.conf.json:4` = `1.0.1` | 理由成立 |
| `e2432f4` | 移除 plugin runtime（BREAKING） | SKIPPED（**方向相反**） | `server/src/plugin/` 完整存在，且 `model_catalog.rs` 的 `configured_plugin_models` 让插件模型参与默认模型解析 | 目标的**有意设计选择**（支持 PR 510/479/483 的插件路线），不是漏搬 |

### MOVED 代表例（我本会话亲自复核）

| commit | 证据 |
|---|---|
| `5cbd263` Cursor 更新后重新应用本地 backend | `local_app/mod.rs:490 ensure_cursor_version`、`:454 cursor_version_change`、`:678 cursor_version_changed`、`:175 supervise_once`、`:239 auto_restore` —— 函数与调用链均在（**纠正既有报告的 MISSING**） |
| `7ce1a3d` 开放回合内继续 goal | `continue_goal`、`goal_state` 9 处、`checkpoint/builder.rs` 快照 |
| `67ca571` goal 创建时间跨 continuation | `goal/handle.rs` `created_at_ms` + 同 call 复用测试 |
| `c8e57ed`/`11d6211`/`9f3baae` 目录持久化/冲突安全写/回放 | `model_catalog.rs` `LAST_COMPLETE_CATALOG` 4 处 |
| `19edc57`/`472f82d` subagent override 按类型 + 变体 | `fn subagent_kind`、`tools/subagent_models.rs` |
| `783d57a` usage 按 provider token 缩放 | `cursor/services/usage.rs` `fn fit_estimates` |
| `e3e3ebb` statsig userID 对齐 JWT subject | `analytics.rs:54 request_cursor_subject` → `:94-111` |
| `980c547`/`08e7ef9` 二进制 BidiAppend | `api/cursor/bidi.rs` `data_binary` 12 处 |
| `cebd7a2`/`20c70f3` 按 rule type 注入 + glob 作用域 | `compile/rules.rs` `fn rule_kind` 9 处、`compile/globs.rs` |
| `b2a4758` skill 目录镜像 | **PARTIAL**：`compile/skills.rs` 主体在，但**编译器报 `fn entry`、`fn builtin_root` 从未使用** → 该镜像的一支是死代码 |
| `0e26361` composer generation sentinel | `local_app/composer_state.rs` `repair_interrupted_generations` 6 处 |
| `ba4e066` 清统计后回收 SQLite | `store/storage.rs` `fn reclaim_storage_space` |
| `6ea72fc` Cursor 进程消失视为停止成功 | `local_app/process.rs` `taskkill_outcome` 7 处 |
| `73ce135` 更新端点改指向 | `tauri.conf.json:38-39` → `linanwanttodo/grok-build-byok` |
| `d4f13eb` MCP 工具动态目录 | `compile/run.rs` `fn dynamic_mcp` 5 处 → `prompting/compiler.rs` |

---

## 3. hainuoli（37 commits，独立历史）

### 计数

| 状态 | 条数 | 说明 |
|---|---|---|
| MOVED | 21 | 协议/子代理/RunInference/Review 核心全落地 |
| PARTIAL | 4 | `1f84c61`、`abbd60a`、`92bf331`、`766d5e1` |
| MISSING | 1 | `a8ed903`（macOS 托盘模板图标，外观级） |
| SKIPPED | 11 | Dependabot 9 条 + macOS DMG/CI 2 条 + LICENSE/README 2 条（部分重叠计数） |

### 高风险项逐条（我本会话亲自复核）

| commit | 主题 | 状态 | 证据 | 缺口（精确到函数） |
|---|---|---|---|---|
| `34bc871` | 让 Agent 走本地后端协议（gate 名单/值） | **MOVED** | 常量 `analytics.rs:16,19,21,24,27,30,33,37,39`；写入 `:138 enable_agent_retries` → 启用表 `:139-148` / 禁用表 `:149-150` → `:159-164`；两条落地路径（本地 token `:55-58` → `:116`；上游 `:59-66` → `:85-92 patch_upstream`）；值级测试 `:254-261` | **⚠ 待核 1 项**：`AGENT_RETRIES_GATE = "nal_agent_retries"`（`:16`）。若 fork/客户端认 `agent_retries`，这条 gate 是 no-op。**测试只断言 8 个 gate 中的 5 个**（漏 `MCP_META_SLIM_GATE`、`MCP_INPUT_SCHEMA_JSON_GATE`、`ENABLE_GOAL_TOOLS_GATE`） |
| `1f84c61` | 双向子代理路由 + fail-open 透传 + remote SSH 代理同步 | **PARTIAL** | 双向：`handlers.rs:916-928 parent_headers`（父子两头独立可缺）、`transport/handle.rs` `TransportParent`；fail-open：`:304 fail_open_upstream` 定义、`can_fail_open` 由真实条件传入 `:562`（非恒值）；SSH：`local_app/proxy.rs:208 is_cursor_host` | **`fail_open_upstream` 全仓仅 3 命中 = 1 定义 + 2 调用（`:837`、`:853`，都在 bidi_handler）**。`run_sse_handler` 与 `run_inference_sse_handler` 的解码失败分支是直接 `proxy::forward`，**不 mark 路由** → 「Bidi/RunSSE/RunInference 三处统一 fail-open」不成立 |
| `0488d3e` | 子代理可选任意已配置 BYOK 模型 | **MOVED** | `inference/service.rs` `subagent_model_config` / `byok_policies` / `resolve_subagent_models`，`run_ready` 真实 emit；`inference/project.rs` Task 描述改写 | 无 |
| `abbd60a` | 子代理携带模型设置且断连后仍可路由 | **PARTIAL** | 协议内携带 + 变体表：`cursor/tools/runtime.rs:117-151`、`conversation/runtime.rs:887-890`、`compile/run.rs:183-187 apply_subagent_model` | **`store/settings.rs` 无任何 subagent 设置结构**（grep `subagent` → 0）；桌面端 `subagent` grep → **0**。变体表是**进程内存**（60min TTL / 256 上限）。结论：**没有持久化设置**，跨重启静默丢失（不是「存了不读」，是「根本没存」） |
| `92d0082` | 客户端持有 RunInference 循环 | **MOVED** | 路由 `handlers.rs:65-68`；handler `:372-465`；循环体 `inference/service.rs:433-543`；不丢帧靠 `transport/output.rs:51-61` 先回放 history | 无 |
| `e69bda0` | BYOK 子代理路由不丢历史 | **MOVED** | `tools/codec/request.rs:144,148`（parent / root parent conversation id）、`compile/run.rs:91-99` 复用同一 `conversation_state` | 无 |
| `0865ab8`/`2d16318` | 文件 review 快照跨 reload + 去向保留 | **MOVED** | 快照：`checkpoint/files.rs` `project_files` → `checkpoint/builder.rs` 在主流程；去向：`services/review.rs:146-159 SessionTable`、`:161-213`、`:355-384`、快路径调用 `handlers.rs:579-589` | **半空壳**：`SessionTable` 是 `OnceLock` **进程内** + 120s TTL，服务重启即失忆 |
| `766d5e1` | 验证二进制首 append 完成一次 Agent run | **PARTIAL** | 解码 `api/cursor/bidi.rs` + 单测；RunInference 全链路测试 `handlers/run_inference_tests.rs` | legacy `AgentRunRequest` 路径**没有**「二进制首 append → 整轮完成」的集成测试 |
| `c9fc1a2` | macOS Dock 可见性 | **MOVED** | 设置 `store/settings.rs:128,139 show_dock_icon` → **真被读取** `src-tauri/src/desktop.rs:249 set_dock_visibility` → UI `AppLifecycleSettingsCard.tsx`（**纠正既有报告「未移植」**） | 无 |
| `a8ed903` | macOS 托盘**模板**图标 | **MISSING（外观级）** | `src-tauri/src/tray.rs:22` `include_image!("./icons/32x32.png")`，全仓 `icon_as_template` 0 命中 | `tray::create` 未设模板标记。不影响任何请求/推理行为 |
| `92bf331` | 大聚合（兼容桩 + live plugins + 桌面修复 + 依赖） | **PARTIAL** | 兼容桩全部挂在真实路由 `handlers.rs:82-129`；插件目录每次调用重扫 `plugin/catalog.rs:70-104` | 无「文件监听/reload」机制（`live`/`watch` grep → 0）；聚合体无法逐项证明全落 |

---

## 4. Yimikami（35 commits，Go 旧架构）

判定原则：**Go 代码结构本身 = SKIPPED（架构被 Rust 取代），但「它修复的行为语义是否在 Rust 侧重新实现」必须单独核实**——不能拿「架构被取代」当作「行为已覆盖」。

### 计数

| 状态 | 条数 | 说明 |
|---|---|---|
| MOVED | 17 | 语义在 Rust 侧真实落地 |
| PARTIAL | 8 | `3638fe1`/`cd08e44`、`a82178e`、`a563c82`、`a1b49f1`、`461d80e`、`e642f5e` |
| MISSING | 1 | 「native Tab 本地消费」本体 |
| SKIPPED | 9 | Go MITM/Go proxy/Go WebSocket 实现、发布文档 |

### 明细

| commit | 主题 | 状态 | 证据 | 缺口（精确到函数） |
|---|---|---|---|---|
| `106f7d9`/`1ba6587`/`ad2b597` | review 计费显式化、去向保留、删除 choice 保留、预留流容量 | **MOVED** | `services/review.rs:12-15`（byok/native 契约）、`:428-436`（native 直转 / BYOK 显式失败）、`:536-558 ensure_configured_review_model`、`store/settings.rs` review 设置读写、`transport/registry.rs` 预留准入 | **缺陷**：`store/settings.rs:755-773` 文档注释写「cleared and review falls back to native billing」，实现只清 `model_id`、保留 `billing: Byok` → 变成「不可用」而非「回退 native」。注释与实现相反 |
| `134f600` | 容量压力下保留已确认的 Bidi 输入 | **MOVED** | `api/cursor/bidi.rs:264-293`（`admit()` 后 `command()`）、`transport/handle.rs:116`（`send().await` 背压，不丢）、`transport/inbox.rs:18-29`（有序去重） | 输入侧无 `try_send` 丢弃；唯一的丢弃是 trace 事件，不损正确性。**这条不是空壳** |
| `7909a41`/`a82178e` | native thinking level 选择 + 变体显示名/推理默认 | **PARTIAL** | 设置→ModelSpec→请求三段闭合：`model/configuration.rs:102,121,196-230`、`compile/model.rs:96-104`、三家 provider 真读 `anthropic.rs`/`openai_chat.rs`/`openai_responses.rs`、UI `CursorModelEditor.tsx:166,169` | **默认值被静默覆盖**：`configuration.rs:199-205` 仅在 `effort.is_none()` 时填配置值，而 `compile/run.rs:179-182` 是「先解析 Cursor 变体参数、后 configure」；变体网格把 `reasoning=high` 当默认 → Cursor 回传默认变体时，配置的 `xhigh`/`max` 不生效 |
| `3638fe1`/`cd08e44` | Anthropic 工具历史 schema 修复 | **PARTIAL** | 配对校验 `model/projection.rs:47-146` → 主路径 `run/engine.rs:196-198`；工具名归一 `projection.rs:174-184`；同角色合并 `anthropic.rs:454-465` | **是「拒绝」不是「修复」**：不一致时 `return Err(Error::Protocol)` 让整个 run 失败；`anthropic_messages` 不做 orphan `tool_result` 剔除/降级 |
| `1a6b99d`/`ced766d` | MITM 仅限 Cursor 自有域名，其余直通 | **MOVED** | `local_app/proxy.rs:188 should_intercept_connect`、`:199 should_intercept_tls`、`:208 is_cursor_host`、反向断言 `:328-349` | 无 |
| `a563c82` | macOS session ownership + 精确证书信任校验 | **PARTIAL** | 三平台精确校验：macOS 指纹比对 `ca/mod.rs:187-206`、Windows DER 逐字节 `ca/windows.rs:15-38`、Linux 内容比对 `ca/mod.rs:213-220`；状态机 `:49-71` | **session ownership 半边缺失**：`CaManager::install_command`（`ca/mod.rs:81-105`）只产出字符串，唯一消费者是状态展示；无提权执行、无信任会话归属记录 |
| `9184d5d`/`0c8247f` | 配置快照安全发布 / 探针不回滚面板编辑 | **MOVED（机制不同）** | 单写者 `store/writer.rs:11-61`（`BEGIN IMMEDIATE` + `close_on_drop`）；探针只写 `llm_calls`、不回写模型行（`control/service.rs` `run_model_test`） | fork 的「快照对象」在 Rust 侧无对应物；由 SQLite 事务保证语义，更强 |
| `4a43380` | WebSocket 连接与代理恢复 | **MOVED（WS 本体 SKIPPED）** | 代理自愈循环 `local_app/mod.rs:175 supervise_once`、`network.rs:18-40/85` 指纹重建 | 目标无 WebSocket 通道（Bidi/RunSSE 走 HTTP，agent 走 HTTP/2），WS 重连锁语义无处对应 |
| `4a692e6` | 单实例窗口 | **MOVED** | `src-tauri/src/desktop.rs:202-206` `tauri_plugin_single_instance::init` | 无 |
| `54b7769` | Linux 关闭 WebKitGTK DMABUF | **MOVED** | `src-tauri/src/lib.rs:15-19`（`tauri::Builder` 之前设置，仅在未设时） | 无 |
| `461d80e` | Cursor 3.32 后 native Tab consumer | **PARTIAL / 本体 MISSING** | Tab RPC 路由 `cursor/services/tab.rs:12-49`、模式映射 `store/settings.rs:231-238`、代理侧 tab 例外 `proxy.rs:158-160,283` | **无本地/native Tab 消费实现**：`tab::forward` 只转发到 Public/Custom 或上游。Tab 可用靠转发，不靠本地推理 |
| `a1b49f1` | Windows native inference | **PARTIAL** | Windows 进程层 `local_app/process.rs`（`CREATE_NO_WINDOW`、`LOCALAPPDATA`、注入 `MOLTEN_GLASS_BACKEND_URL`） | **`backend_override_platform` 在 Windows 恒 `Ok(None)`**（自注「tasklist cannot expose the full command line」）→ `reconcile_cursor_backend` 在 Windows 永远走「请点重启」分支，「当前是否用本地后端」不可判定 |
| `e642f5e` | 代理响应 CORS 头 | **PARTIAL** | 控制面 CORS `control/mod.rs`；Cursor 面 `cursor/services/account.rs:337-347`；跨源白名单 `api/cursor/handlers.rs:244-272` | 通用代理/本地路由响应不注入 ACAO（`api/cursor/proxy.rs` 按上游原样回传）。目标改用「默认拒绝 + 单 origin 白名单」更强策略 |
| Go MITM/Go proxy/Go WS/发布文档 | — | **SKIPPED** | Rust MITM（`local_app/proxy.rs`）+ axum 服务取代；`.github/workflows/release.yml` 自成一套 | 理由成立 |

---

## 5. 48 个 open PR 对照

### 计数

| 状态 | 条数 | 占比 |
|---|---|---|
| MOVED | 19 | 40% |
| PARTIAL | 16 | 33% |
| MISSING | 13 | 27% |

### 明细表

| PR | 主题 | 规模 | 状态 | 证据（目标 文件:行号） | 缺口（精确到函数/符号） |
|---|---|---|---|---|---|
| 515 | 子代理 run 空 message_id | +192-21 | **MOVED** | `conversation/runtime.rs:820 fill_missing_user_message_id` → **主路径调用 `:875`**，测试 `:1193-1208` | 无 |
| 514 | prompt_cache_key 会话级稳定键 + 模型测试省略 | +178-6 | **MOVED** | `provider/mod.rs:138-156 apply_openai_prompt_cache_key`（`None` 则省略）、`cache_key` 来源 `openai_chat.rs:67`、`openai_responses.rs:71`，调用 `:90`/`:87`，值级测试 `:229-244` | 无（**纠正既有报告「原生 provider 写死 cursor-byok」**） |
| 513 | parent 头容错 + message_id + WriteSession 事务安全 | +299-119 | **MOVED** | `handlers.rs:916-928 parent_headers`（两个头独立可缺）、调用 `:625`、`:769`；`store/writer.rs` `WriteSession` 5 处 | 无 |
| 512 | Auto-review（审查 Shell/WebFetch/MCP） | +1253-15 | **MISSING** | grep `auto_review` → **0**；无 `server/prompt/cursor/auto_review/`、无 `cursor/tools/auto_review.rs` | 整特性缺失 |
| 510 | copilot-auth 内置插件 | +1842-1 | **MISSING** | 无 `server/plugins/` 目录、无 `plugin/builtin.rs`；`copilot` grep → 0 | 插件运行时在（`plugin/{catalog,registry,worker}`），**插件本体缺** |
| 498 | Remote SSH 指南与设置页帮助 | +2718-404 | **MOVED** | `docs/remote-ssh.md`、`support/remote-ssh/`、`README.md`、设置页帮助卡片 | 无 |
| 497 | 插件账号管理 UI + 资源删除 | +3093-498 | **PARTIAL** | 有 `ControlPluginResourcePanels`：`features/plugins/PluginResourcePanels.tsx` + 服务端资源删除路由 | 客户端 `ResourceAccountList` / `useAccountManager` / demo fixture / 测试缺失 |
| 496 | 模型别名（failover 组） | +6760-626 | **MISSING** | grep `model_aliases`/`alias_name`/`resolve_model_aliases`/`AliasesPage` → **全 0**；migrations 无别名迁移 | 整特性缺失 |
| 495 | 用户目录安装插件 + 内置预装 | +959-56 | **MISSING** | grep `pick_plugin_directory`/`user_install`/`plugin/builtin.rs` → **全 0** | 整特性缺失 |
| 494 | 俄语本地化 | +582-7 | **MISSING** | `apps/desktop/src/i18n/locales/` 只有 `en-US.json`、`pt-BR.json`、`zh-CN.json`；`ru-RU` grep → 0 | 整特性缺失 |
| 493 | HTTP/2 agent 监听 + agentn_url + agent_tls | +7768-756 | **MOVED**（审计窗口内并发落地） | `local_app/agent_tls.rs:47,55`（`set_agent_origin`）、`api/cursor/run_http2.rs`、`server_config.rs:20,25,42,62,67`（`agent_url_config` + `HTTP2_CONFIG_FORCE_ALL_DISABLED`）、`network.rs:85 cursor_http2_client`、`app.rs:85` 挂 router、`local_app/mod.rs:599 start_agent_listener`、依赖 `Cargo.toml:40 rcgen,53 tokio-rustls`；`cargo check` 通过 | 审计开始时尚不存在（见 §0）。**需实机验证**（见 §8） |
| 492 | Claude OAuth 订阅插件 | +2551-6 | **MISSING（插件本体）/ MOVED（宿主）** | 宿主 worker 录制修复在 `plugin/worker.rs`；`claude_auth` grep → 0 | `server/plugins/build-in/claude-auth/*` 不存在 |
| 491 | App API 设置卡 + 桌面管理路由 | +1016-68 | **MISSING** | grep `app_api`/`AppApiSettingsCard` → **0**；`control/` 无 `app_api.rs` | 整特性缺失 |
| 485 | 子代理 message_id + 隐私路由 + todo 投影 + DeepSeek 回放 | +404-14 | **PARTIAL** | message_id：`runtime.rs:820/875`（同 515）；`compatibility.rs` 兼容桩在真实路由 | 「todo 投影」与「DeepSeek 回放」未逐项确认到函数级 |
| 484 | Windows 子代理无 message_id + TransportParent 可空 | +237-22 | **MOVED** | `handlers.rs:916-928`（可空）、`transport/handle.rs` `TransportParent`、`compile/run.rs` message_id 填充 | 无 |
| 483 | CodeBuddy CN 插件 + 资源 automation + ModelListResult 分页 | +5072-211 | **MISSING** | `codebuddy` grep → 0；plugin 子系统无 automation/调度代码 | 整特性缺失 |
| 479 | OpenCode free 插件 | +1211-121 | **MISSING** | `opencode` 仅 3 命中且都是**请求头模板**（`provider/router.rs:629-643`），与插件无关 | 插件本体缺失 |
| 474 | 系统代理变更后重建缓存客户端 | +83612-8760 | **MOVED** | `network.rs:18-40`（fingerprint 缓存客户端按代理配置重建）、`:85 cursor_http2_client`、`local_app/mod.rs:175 supervise_once` | 无 |
| 466 | Antigravity 额度冷却 + 刷新 | +649-119 | **MISSING（插件本体）** | `antigravity` grep → **0** | 宿主 resource action 在，插件内容缺 |
| 460 | 上下文窗口默认 200k + provider 估算用量 | +306-2 | **MOVED** | `checkpoint/builder.rs:22 DEFAULT_CONTEXT_WINDOW_TOKENS = 200_000`、`:322`、值级测试 `:331-332` | 无 |
| 459 | Grok OAuth 续期 + 思考强度透传 | +1073-59 | **PARTIAL** | 思考强度透传在（`configuration.rs` effort → provider）；宿主插件协议在 | `grok_auth` grep → 0，插件本体缺 |
| 458 | Windows cmd 参数转义 | +7-8 | **MOVED** | `src-tauri/src/desktop.rs:53` `Command::new("cmd").args(["/K"]).raw_arg(&command)` | 无 |
| 447 | 模型别名/Team 配置 + CLI 启动器 | +1120-2 | **PARTIAL** | Team 配置：`compatibility.rs:41 team_configuration` + 测试 `:165-190` | 别名机制（0 命中）；`support/` 下无 `cursor-cli/` 启动器（只有 `benchmarks|cursor-capture|cursor-protocol-extractor|remote-ssh`） |
| 437 | Antigravity 模型/额度 + 分组开关 + beta 流水线 | +2847-1037 | **MISSING** | `antigravity` grep → 0 | 整特性缺失（插件 + 分组开关 API/UI + CI beta 触发） |
| 433 | 代理路由加固（CONNECT 直通/外部 stub/非 tab 本地路由） | +72-4 | **MOVED** | `local_app/proxy.rs:158-161 route_locally`、`:188/:199` 拦截判定、`:208 is_cursor_host`、`:283 should_route_locally` + 测试 `:313` | 无 |
| 424 | 中断不静音被保留的 Task 子代理 | +58-1 | **MISSING** | `cursor/tools/runtime.rs:387-395`：`interrupted_ids.push(*id)` 在 `keep_running` 判定**之前**且无条件执行，`:403-404` 全量并入 `interrupted` | PR 的修复正是把该 push 移进 `if !keep_running`。**被保留的 Task 仍被标记 interrupted → 事件被静音**，且无对应测试 |
| 423 | Anthropic refusal 不执行工具块 | +78-15 | **PARTIAL** | `provider/anthropic.rs:219` 已把 `refusal` 映射为 `FinishReason::Stop` | 无 `refused` 标志、无工具块抑制；`:242-247` 在 `saw_tool` 时仍判 `ToolUse` → refusal 与工具块并存时工具仍可能执行 |
| 421 | OpenAI Responses 文本对账按 output item 作用域 | +79-0 | **MISSING** | `provider/openai_responses.rs:114-115` 仍是**单个共享** `text_open/text`，用于 `:146`（output_text.done）与 `:174`（output_item.done） | 无 `text_index` / `enter_response_text_item`；多 output item 的文本会互相污染 |
| 420 | MCP schema 整数约束归一化 | +182-31 | **MISSING** | grep `normalize_json_schema_integer_constraints` → **0** | 函数不存在 |
| 378 | 自动压缩耐久可恢复 | +1082-58 | **MOVED** | `model/token_count.rs` 被压缩/路由/checkpoint 调用；`run/compaction.rs`；checkpoint 快照 | 无（以百分比预算实现，语义更强） |
| 375 | ResumeAction 显式消费 | +295-18 | **MISSING** | `conversation/runtime.rs:392-394` **代码注释自证未实现**；`compile/action.rs:48` 把 `ResumeAction` 列为不支持；`:1134` 仅用于名字 | 无任何消费 `ResumeAction.request_context` 的实现 |
| 364 | 工具调用 ID 上限 64→256 | +6-6 | **MOVED** | `model/inference.rs:6 PROVIDER_TOOL_CALL_ID_MAX_CHARS = 256`、`:111` | 无 |
| 360 | Grok & Codex 官方订阅 OAuth + 账号池 | +64374-6896 (571 文件) | **MISSING** | `account_pool` grep → 0；仅插件 SDK 通用 OAuth（`plugin/oauth_callback.rs`），无账号池/轮换 | 整特性缺失（超大规模 PR） |
| 354 | 允许重复自动压缩 + 截断移至投影层 | +505-77 | **MOVED** | 重复压缩测试 `tests/tool_round.rs:832 one_run_can_auto_compact_again_after_more_tool_output`（实测通过）；截断投影层 `model/tool_result_replay.rs:7 project_tool_result` → **真实调用 `model/projection.rs:183`** | 无（**纠正既有报告**：既称「无 truncation.rs/project_tool_result」，实际是同名功能放在 `tool_result_replay.rs` 且在投影主路径） |
| 353 | 压缩阈值可配置 | +433-64 | **MOVED** | `store/settings.rs:17 COMPACTION_SETTINGS_KEY`、`:153-157 default_compaction_percent`、`:224` 区间校验、`:804/:819` 读写；`run/compaction.rs:22-31` 百分比预算 | 无（百分比实现替代原 reserve 语义） |
| 350 | 配置的自定义上下文优先 | +69-38 | **PARTIAL** | `compile/context.rs:76,115,310 custom_subagents` 合并在主路径 | 「优先级排序」语义未逐行确认；合并存在但排序/去重策略未证 |
| 345 | 全局 Cursor 规则持久化 + 注入 | +527-8 | **MOVED** | `compile/rules.rs:20-60 fn rule_kind`（Global→Always 等）；`server/tests/local_rules_context.rs` 存在 | 无 |
| 343 | 压缩提示词运行时可配置 | +63-9 | **MOVED** | `run/engine.rs:819 compaction_prompt_override()` 覆盖默认 INSTRUCTIONS | 无 |
| 312 | Windows/macOS 发布签名可配置 | +127-7 | **MOVED（接口形态不同）** | `.github/workflows/release.yml:37-43`（校验签名密钥）、`:139-140`（`TAURI_SIGNING_PRIVATE_KEY` 注入） | 与 PR 的「通用签名配置接口」不同，但签名能力在 |
| 245 | orchestration 工具 + Projects mode + proto 再同步 | +2872-212 | **MISSING（工具集）** | `orchestration` 全仓仅 1 命中且是**注释文字**（`tool_call_dispatch/search.rs:2`） | `orchestration` 工具集不存在；proto 再同步已完成（`ccbf3e5` Cursor 3.32.24） |
| 237 | 会话标题生成与持久化 | +331-9 | **MOVED** | `services/conversation_title.rs`（11 处引用，含 NameTab 路由） | 无 |
| 229 | 中和不可信正文中的结构标签 | +166-8 | **MOVED** | `cursor/prompting/neutralize.rs`（35 处引用，被 compiler/usage/context 使用） | 无 |
| 211 | 保留 grep/ls 工具结果 | +304-3 | **MOVED** | `model/tool_result_replay.rs:22 replay_limit`（Read 64KiB / GenerateImage-WebSearch 16KiB 等）+ `compact_*`，投影主路径 `projection.rs:183` | 无（**纠正既有报告「回放路径未截断」**：回放路径有按名截断与压缩，正是 PR 211 语义） |
| 210 | 瞬时过载流式重试 | +311-16 | **MOVED** | `run/model_retry.rs should_retry`（6 处引用）+ 主循环调用 | 无 |
| 208 | 按模型自定义系统提示词 | +486-9 | **PARTIAL** | 插件系统提示词按 agent+model：`compile/run.rs:197-229 apply_plugin_system_prompt`（`:229` 真传 `model.model_id`）、`:500` 实现 | **仅全局 + 插件维度**；`store/settings.rs` 无「按模型」自定义提示词字段，桌面端无对应设置项 |
| 196 | 本地快速编辑 + 终端 Generate-in-Terminal | +1908-52 | **PARTIAL** | 终端拉起在：`src-tauri/src/desktop.rs:43-72 open_terminal_with_command`（三平台） | `generate_in_terminal` grep → **0**：推理侧接线与「本地快速编辑」未见 |
| 194 | 渠道分组 + 上游模型发现 | +3507-606 | **PARTIAL** | 分组在：`store/models.rs group_name`（42 处引用）、`api/byok/models.rs` 公共 id | **上游模型自动发现**未见（`discover`/`model_discovery` grep → 0） |
| 193 | WebSocket Fast + MCP hub + 崩溃安全用量统计 | +2008-11 | **PARTIAL** | 用量持久化在：`store/llm_calls.rs:71 INSERT INTO llm_calls`、`:115,124,141,188,199` 逐步落盘（崩溃安全） | WebSocket Fast 通道与 MCP hub 本体未按原形态实现（由 Rust 架构替代） |

### 三个 PR 的状态变更说明（相对既有报告）

| PR | 旧判定 | 本次判定 | 依据 |
|---|---|---|---|
| 493 | PARTIAL（核心缺失） | **MOVED** | 审计窗口内被并发实现并编译通过（§0） |
| 514 | PARTIAL | **MOVED** | `provider/mod.rs:138-156` + 两个 provider 真实调用 + 值级测试 |
| 354 | PARTIAL | **MOVED** | `projection.rs:183` 真实调用 + `tool_round.rs:832` 重复压缩测试通过 |

---

## 6. 现有 `FORK-AUDIT-REPORT.md` 的 6 处结论错误（必须更正）

同日更早的审计报告有多条结论已被并发修改推翻或本就误判。逐条给出裁决证据：

| # | 旧报告结论 | 实际 | 裁决证据 |
|---|---|---|---|
| 1 | 「PR 493 的 `agent_tls` 尚未移植」（`run_http2.rs`/`agent_tls.rs` 不存在） | **两者已存在且接线完整** | `local_app/agent_tls.rs`、`api/cursor/run_http2.rs`（00:58–00:59 创建）、`server_config.rs:42,67`、`network.rs:85`、`app.rs:85` |
| 2 | 「5cbd263 的 reconcile 循环未见等价物」 | **存在，且在主路径** | `local_app/mod.rs:490 ensure_cursor_version`、`:454`、`:678`，被 `:175 supervise_once` / `:239 auto_restore` 调用 |
| 3 | 「ApexGP `bd1e8a5`/`ff97fae` PARTIAL，靠 `ScrollableContent.tsx` 的 ResizeObserver 抵账」 | **不成立**：那是虚拟滚动自身测量，与诊断日志视图抑制噪点不是同一行为 | `shared/virtual/ScrollableContent.tsx`、`shared/scrollable/useScrollableModel.ts` 均为列表测量 |
| 4 | 「hainuoli `c9fc1a2` Dock 可见性未移植」 | **已端到端接线** | `store/settings.rs:128,139` → `src-tauri/src/desktop.rs:249` → `AppLifecycleSettingsCard.tsx` |
| 5 | 「`1f84c61` fail-open 接了三处（`handlers.rs:327,387,478`）」 | **只接了两处**，且 `:478` 是函数签名行 | `grep fail_open_upstream` = 1 定义（`:304`）+ 2 调用（`:837`、`:853`） |
| 6 | 「PR 354/211 缺 `model/truncation.rs`、`project_tool_result`」 | **存在同功能实现**，在 `model/tool_result_replay.rs` 且被 `projection.rs:183` 真实调用 | 同上表 354/211 行 |

---

## 7. 按严重度排序的缺口

### P0 — 真实执行路径上的行为缺陷（已存在代码的错误行为）

| # | 缺口 | 位置 | 影响 | 对应 PR/commit |
|---|---|---|---|---|
| 1 | **消息中断会静音它特意保留的 Task 子代理** | `cursor/tools/runtime.rs:387-395`（push 在 `keep_running` 判定前且无条件）、`:403-404` | 用户点中断 → 子代理继续跑但输出被当 interrupted 丢弃 → 子代理结果静默丢失 | 424（MISSING） |
| 2 | **OpenAI Responses 多 output item 文本互相污染** | `provider/openai_responses.rs:114-115` 共享累加器，用于 `:146`、`:174` | 一次响应含多个 message item 时，第 2 个 item 的最终文本会与第 1 个的 delta 对账 → 重复/错乱文本 | 421（MISSING） |
| 3 | **Anthropic refusal 与工具块并存时工具仍会执行** | `provider/anthropic.rs:219`（refusal→Stop），但 `:242-247` 在 `saw_tool` 时判 `ToolUse` | 模型拒绝后仍发起工具调用 → 用户预期「被拒绝」但实际执行了 Shell/Edit | 423（PARTIAL） |
| 4 | **模型级思考强度被 Cursor 默认变体静默覆盖** | `model/configuration.rs:199-205`（仅 `effort.is_none()` 时填）与 `compile/run.rs:179-182`（先解析后 configure）顺序冲突 | 用户配置 `xhigh`/`max`，Cursor 回传 `reasoning=high` 时按 high 执行、无提示 | Yimikami `a82178e`/`7909a41`（PARTIAL） |
| 5 | **删除 review 模型时注释所述「回退 native 计费」不成立** | `store/settings.rs:755-773`（注释）vs 实现只清 `model_id` 保留 `billing: Byok` | 评审功能进入「配置缺失」不可用态而非回退，直到用户重选 | Yimikami `ad2b597` |
| 6 | **fail-open 覆盖面名不副实** | `fail_open_upstream` 仅 `handlers.rs:837`、`:853`（均在 bidi） | RunSSE / RunInference 解码失败后不 mark 路由，路由状态与实际流向不一致 | 1f84c61（PARTIAL） |
| 7 | **`ResumeAction` 的 request_context 被丢弃** | `conversation/runtime.rs:392-394`（注释自证）、`compile/action.rs:48` | 断点续跑依赖引擎通用 Resume 路径，显式 resume 上下文丢失 | 375（MISSING） |

### P1 — 成块功能缺失（整特性）

| # | 缺口 | 证据 | 对应 |
|---|---|---|---|
| 8 | **全部内置插件本体** | 无 `server/plugins/build-in/*`；`plugin/builtin.rs` 不存在；`copilot`/`claude_auth`/`grok_auth`/`antigravity`/`codebuddy` 全 0 命中 | 510, 510, 492, 459, 466, 483, 479, 437, 495 |
| 9 | **Auto-review** | `auto_review` 0 命中；无 prompt 目录、无工具钩子 | 512 |
| 10 | **模型别名 / failover 组** | 4 个符号全 0；migrations 无别名迁移 | 496（+447 的一半） |
| 11 | **App API 管理** | `app_api` 0 命中；`control/` 无 `app_api.rs` | 491 |
| 12 | **官方订阅账号池** | `account_pool` 0 命中；仅通用插件 OAuth | 360 |
| 13 | **Orchestration 工具集** | `orchestration` 仅 1 处注释命中 | 245 |
| 14 | **上游模型自动发现** | `discover`/`model_discovery` 0 命中 | 194 的一半 |
| 15 | **Generate-in-Terminal 推理接线** | `generate_in_terminal` 0 命中（仅终端拉起在） | 196 的一半 |
| 16 | **按模型自定义系统提示词** | 仅全局 + 插件维度；无 per-model 字段与 UI | 208 的一半 |
| 17 | **俄语本地化** | locales 仅 `en-US/pt-BR/zh-CN` | 494 |
| 18 | **MCP schema 整数约束归一化** | 函数不存在 | 420 |
| 19 | **native Tab 本地消费** | `tab::forward` 只转发，无本地补全推理 | Yimikami `461d80e` |
| 20 | **应用内故障采集/脱敏/诊断面板** | 无 `diagnostics` 模块、无面板、无 `redact_*` | ApexGP 24 条 diagnostics |
| 21 | **Cursor 更新后 reconcile（Windows 分支）** | `process.rs backend_override_platform` 在 Windows 恒 `Ok(None)` | Yimikami `a1b49f1` |
| 22 | **强制终止 + 僵尸进程判定** | 超时直接 Err，`pgrep` 把僵尸算活 | ApexGP `3e11b65` |

### P2 — 空壳 / 半空壳（代码在但效力打折）

| # | 形态 | 位置 | 说明 |
|---|---|---|---|
| S1 | **编译期 dead_code：技能目录镜像的一支** | `cursor/compile/skills.rs:102 fn entry`、`:169 fn builtin_root`（`cargo check` 报 `never used`） | b2a4758 的镜像只跑通一半，两个辅助函数无人调用 |
| S2 | **设置只有内存、无持久化** | `cursor/tools/subagent_models.rs`（60min TTL/256 上限）；`store/settings.rs` 无 subagent 字段；桌面端 `subagent` 0 命中 | 子代理变体选择跨重启静默丢失 |
| S3 | **会话表是进程内 `OnceLock`** | `services/review.rs:146-159`（+120s TTL） | 服务重启后迟到 exec result 掉回 agent 路径 |
| S4 | **gate 测试只断言 8 个中的 5 个** | `analytics.rs:254-261` vs 定义 `:21,27,39` | 3 个 gate 被误改为 false 时测试仍绿 |
| S5 | **gate 名待核** | `analytics.rs:16 "nal_agent_retries"` | 若客户端认 `agent_retries`，该 gate 为 no-op |
| S6 | **死常量/死助手** | `review.rs:76 is_review_path`（仅测试调用）、`REVIEW_PATHS`；评审路由在三处（`handlers.rs:70-81`、`local_app/proxy.rs:243-245,298-300`）手工重复 | 漏改一处即路由与常量不一致 |
| S7 | **`install_command` 只产出字符串** | `local_app/ca/mod.rs:81-105`，唯一消费者是状态展示 | 「session ownership」无执行路径 |
| S8 | **评审流不随客户端断开取消** | `review.rs:676-740 run_review_loop` 无 `CancellationToken`；`emit` 返回值被忽略 | 断开后继续烧 token 至 20 轮/300s |
| S9 | **控制消息不回流评审** | `review.rs:325-329 classify_append` 把 `ExecClientControlMessage` 判为 `NotReview` | 取消评审实际无效（与 S8 叠加） |
| S10 | **编辑器私有接口暴露** | `review.rs:1641 session_table_for_tests` 是 `pub(crate)` 但返回私有 `SessionTable`（编译警告） | 测试便利接口，非功能缺陷 |

**明确未发现的空壳**（我按「有无调用方/有无读取方」逐条查过，均不可达性不成立）：`can_fail_open`（非恒值，由 `handlers.rs:562` 真实分支传入）、`project_tool_result`（`projection.rs:183`）、`project_files`（checkpoint 主流程）、`review_bidi_append`（`handlers.rs:579-589` 快路径 0）、`ensure_cursor_version`（5s supervisor 内）、`repair_interrupted_generations`、`fill_missing_user_message_id`（`runtime.rs:875`）、`apply_openai_prompt_cache_key`（两个 provider 各一处）、`dynamic_mcp`（`compile/run.rs` → compiler）、`show_dock_icon`（三层闭合）。

---

## 8. 需实机验证项

| # | 待验项 | 为什么静态无法定论 | 建议的最快验证 |
|---|---|---|---|
| 1 | **PR 493 的 HTTP/2 agent 监听在真实 Cursor 3.32.24 下是否被采用** | 审计窗口内刚移植完成，仅有 `cargo check` 通过；`agentn_url` 是否真被客户端读取取决于 Cursor 行为 | 启动后看日志 `HTTP/2 agent listener ready` + `127.0.0.1:47321` 是否被 Cursor 建连；断网验证语音输入 |
| 2 | **`nal_agent_retries` vs `agent_retries` 的 gate 名** | 无 fork 源码可对照（fork 在沙箱外） | 抓一次真实 `BootstrapStatsig` 响应，确认键名被客户端消费（或对照 fork `analytics.rs` 原文） |
| 3 | **思考强度默认值覆盖（P0-4）是否在真机触发** | 取决于 Cursor 是否每轮回传 `reasoning` 变体参数 | 配置 `xhigh`，抓 provider 请求体看 `thinking.budget`/`reasoning.effort` 实际值 |
| 4 | **消息中断静音 Task（P0-1）** | 需真实点击中断 + 观察子代理 SSE 帧是否被丢 | 中断一次长 Task，看子代理输出是否还在 UI 上增长 |
| 5 | **OpenAI Responses 多 item 文本污染（P0-2）** | 取决于上游是否真在一个响应里发多个 message item | 用会「说话→工具→再说话」的 gpt 模型跑一轮，看文本是否重复 |
| 6 | **Windows 上 Cursor 是否指向本地后端** | `backend_override_platform` 在 Windows 恒 `None`，程序自身不可判定 | Windows 机器上查实际启动命令行 / `MOLTEN_GLASS_BACKEND_URL` 是否生效 |
| 7 | **CA 安装后状态回读** | `install_command` 只给字符串，需用户手动执行 | macOS 手动执行后看 CA 状态是否从 `Untrusted` 变 `Ready` |
| 8 | **评审取消是否真的无效（S8/S9）** | 需真实取消一次评审并观察 token 消耗 | 发起 bugbot 评审后关闭会话，看 `llm_calls` 是否继续增长 |
| 9 | **`updates_paused` 三档镜像在真实 release 流程的完整链路** | 依赖 release 流水线实际产物 | 走一次 draft release 全流程 |
| 10 | **跨源策略是否阻断某个 Cursor 端点（Yimikami `e642f5e`）** | 取决于渲染进程是否对本地端点做跨源 fetch | 开 DevTools 看是否有 CORS 报错 |

---

## 9. 审计方法与可信度声明

- **目标侧**：全部用 `read_file` / `grep` / `cargo` 在真实工作区验证，每条结论有 `文件:行号`。运行时证据：`cargo test -p cursor-server` **全绿**（exit 0，含 `tool_round` 21 项、`goal`、`compaction`、`prefix_stability`、`local_rules_context`、`knowledge_rules` 等）；`cargo check -p cursor-server` 在并发改动后**通过**。
- **fork 侧限制（必须说明）**：三个 fork 目录位于子代理沙箱根之外，子代理**无法 `git show`**，因此 fork 表的目标侧结论是我用「commit 清单（本地 `git log`，权威）+ 目标侧符号与调用点复核」得出的；fork 里的原始 diff 未逐字节对照。凡我本会话亲自复核的行已标注；其余沿用先前梳理并已剔除被推翻项。
- **工作区漂移**：审计期间有并发写入（§0）。本报告以 **2026-12-02 审计结束时的快照** 为准；`agent_tls.rs`/`run_http2.rs` 目前仍是**未跟踪文件**，若被回退，PR 493 结论需回到 MISSING。
- **未做**：未修改任何代码，未提交，未运行 GUI 实机测试（§8 全部未执行）。

