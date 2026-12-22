# Catrace 硬约束台账

登记“不能靠 AI 自觉，必须由代码、测试、静态检查或 CI 兜底”的长期约束。这里只列高价值代表项，不复制完整测试清单；判断规则见 [AI 工程体系](README.md)。

## 已有硬约束

| 约束（不变量） | 当前载体 / 文件 | 验证方式（生效入口） |
|---|---|---|
| **React-only 契约**：应用组件与依赖不能重新引入 Vue / Naive UI / Pinia 或旧桥接 | `scripts/test-react-only.mjs`；相关约束说明见 [前端架构](../../architecture/react-migration/README.md) | `pnpm test`；重点断言 `.vue` 文件、源码导入、`package.json` / `pnpm-lock.yaml` / `vite.config.ts` |
| **Toast 单源渲染**：Toast 内容只经 Event Bus 由独立 Toast 窗渲染，主窗页面不得创建第二张卡 | `AGENTS.md` 规则 7；`src/app/windows/ReminderToast.tsx`；`src/app/windows/toast/`；`src-tauri/src/bus.rs` | `pnpm test` 中 `scripts/test-source-contracts.mjs` 的 `main-window pages have no second Toast renderer or card imports`；`src/app/windows/toast/toast.test.mjs`；`scripts/test-react-toast-cards.mjs` |
| **Tauri 命令注册一致性**：前端字面量 `invoke` 的命令名必须存在于 Rust handler 注册表 | `src-tauri/src/lib.rs` 的 `generate_handler!`；`src/api/tauri.ts`；`src/plugins/pluginApi.ts` | `scripts/test-source-contracts.mjs` 的 `every literal invoke command is registered in tauri::generate_handler!`（随 `pnpm test` 执行） |
| **版本四处同步**：`package.json`、`src-tauri/tauri.conf.json`、`src-tauri/Cargo.toml`、`src-tauri/Cargo.lock` 必须一致，版本号通过脚本更新 | `scripts/set-version.mjs`、`scripts/test-version-sync.mjs`；[版本管理](../../reference/version-management.md)；`AGENTS.md` 规则 6 | `pnpm test` / `node --test scripts/test-version-sync.mjs`；CI 中检查；发布前仍按版本管理流程操作 |
| **插件配置 `enabled` 归属**：整包写配置时缺省保留宿主持久化的 `enabled`；WebView 与 sidecar 共用同一合并/写入入口与进程内读改写临界区 | `src-tauri/src/plugin_config.rs`（`merge_plugin_config_preserving_enabled`、`set_plugin_config_preserving_enabled`）；`src-tauri/src/plugins.rs`；`src-tauri/src/plugin_sidecar.rs` | `cargo test --manifest-path src-tauri/Cargo.toml --locked --offline --lib plugin_config::tests`；相关文档见 [配置与运行数据分离](../../architecture/desktop-event-os/插件配置和运行数据必须分开存储.md) |
| **插件活跃查询双语义**：`plugin.activity.getMinute()` 按分钟融合口径（本地输入累计 ≥15 秒，包含插件来源）；`getNow()` 只判断此刻本机使用（最近本地输入样本有效，不包含分钟级插件来源）；旧 `get()` 仅是 `getMinute()` 兼容别名 | `src-tauri/src/activity.rs`；`src-tauri/src/signal.rs`；`src-tauri/src/plugin_api/events.rs`；`src-tauri/src/plugin_sidecar.rs`；`src/plugins/pluginApi.ts`；[活跃查询说明](../../features/plugin-center/plugin-activity-getMinute-与-getNow.md) | `cargo test --manifest-path src-tauri/Cargo.toml --locked --offline --lib activity::tests`、`signal::tests`、`plugin_api::events::tests`、`plugin_sidecar::tests`；插件来源与历史修正见 `db::tests` |
| **全屏休息门控**：按 2 秒现场检查 `reminder-fullscreen-*` 窗口存在性累计本分钟时长，达到 15 秒才形成强制的 `host.fullscreen` gate；不维护跨分钟布尔 flag | `src-tauri/src/activity.rs`（`FULLSCREEN_GATE_MIN_SECONDS` / `fullscreen_gate_applies`）；`src-tauri/src/lib.rs`（`next_fullscreen_seconds` 与采样）；[settle 约束](../../features/fullscreen-reminder/settle只看全屏窗口是否存在-不要缓存fullscreen_active.md) | `cargo test --manifest-path src-tauri/Cargo.toml --locked --offline --lib activity::tests` 与 `cargo test --lib fullscreen_`；`window_manager::shared::tests` 覆盖多屏标签 |
| **活跃来源融合与迟到修正**：插件正向来源优先但不压全屏；同一分钟同一来源正向证据单调；缺失分钟不当成已采集；迟到来源只修历史记录，不重放提醒 | `src-tauri/src/activity.rs`；`src-tauri/src/db.rs`（`upsert_activity_source`、`settle_record_from_sources`、`recompute_record_active`）；`src-tauri/src/plugin_api/events.rs`；[来源上报](../../features/plugin-center/plugin-activity-observe-来源上报.md) | `cargo test --manifest-path src-tauri/Cargo.toml --locked --offline --lib activity::tests`、`db::tests`、`plugin_api::events::tests`、`plugin_sidecar::tests` |
| **插件安装安全与停用门闩**：拒绝路径穿越、非法链接、超限归档与 host 保留 id；停用插件不提供可执行源码或运行时 | `src-tauri/src/plugins.rs`（`validate_id`、安装/解压与 `ensure_enabled` 路径）；`src-tauri/src/plugin_repository.rs` | `cargo test --manifest-path src-tauri/Cargo.toml --locked --offline --lib plugins::`、`plugin_repository::tests`；前端加载门闩由 `scripts/test-plugin-loader.mjs` 覆盖 |
| **插件存储隔离**：`plugin_storage` 按宿主绑定的 `plugin_id` + `key` 隔离，key 不允许命名空间逃逸 | `src-tauri/src/db.rs`；`src-tauri/src/plugin_commands.rs`（`validate_storage_key`）；`src-tauri/src/plugin_api/mod.rs` | `cargo test --manifest-path src-tauri/Cargo.toml --locked --offline --lib db::tests`、`plugin_commands::tests` |

## 新约束如何登记

1. **先判定是否值得固化**：重复出现、跨模块、会破坏用户数据/安全/核心体验、或已有明确回归成本的，登记为硬约束；一次性的偏好或纯口味调整不新增台账项。
2. **优先机械化**：先尝试架构/API、类型、静态契约或回归测试。能写成确定性检查的，不要只写进 skill 或 `AGENTS.md`。
3. **补验证并实跑**：在正确层级添加检查，运行对应命令确认能失败于旧实现、通过于新实现；把“载体/文件 + 验证方式”写入本表。不要登记没有执行过的命令。
4. **无法机械化的才写文档**：例如产品取舍、权限边界、跨平台暂不可自动化行为，必须写清原因、适用范围和人工检查方法，放进对应 skill / feature 文档 / `AGENTS.md`，而不是堆成万能规则。
5. **去重与退役**：如果旧文档规则已被新测试/静态检查完全覆盖，删短 prose 并改为指向验证入口；若约束被删除或被替代，同步修改本表和旧文档，避免台账过期。
6. **保持稳定引用**：登记文件路径、符号或测试名即可，不写易变行号、测试数量或一次性日期；命令以仓库现有脚本和 [测试策略](../../reference/test-strategy.md) 为准。
