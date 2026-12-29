# Catrace Link（内置插件）

宿主内置插件（id `mobile`，与久坐提醒同一层级）：和 Android 端 **Catrace Link**（独立仓库 `Catrace-Mobile`）配对后，手机的新通知弹成桌面卡片并可在电脑上直接回复；手机亮屏时间计入宿主活跃。

> 不是外部插件（不走插件中心仓库安装），也不用 Node sidecar。入口在「功能插件」页，由插件中心开关启停，配置保存在 `plugin_config:mobile`。

## 入口与行为

- 入口：**功能插件 → Catrace Link**（内置插件列表项，`PluginCenter` 通过 `builtins` 数组同时承载久坐提醒与 Catrace Link）。详情页由 `src/app/pages/plugins/MobileSettings.tsx` 渲染，使用宿主 `SettingsCard` / `SettingsCardRow`。系统设置页不包含 Catrace Link 卡片。
- 启停：插件中心开关调用 `set_mobile_bridge_enabled`，持久化 `plugin_config:mobile.enabled`（默认 `true`）。关闭时停止监听、清除手机屏幕状态并停活跃上报；重新打开时按当前端口重新监听。
- 设置页内容（三组）：配对与连接（服务状态/刷新、附近的手机搜索与发起配对、电脑名称、监听端口与保存、配对令牌显示/复制/重新生成、按本机 IPv4 生成的配对链接与复制作为兜底）、已配对设备（在线/屏幕亮灭/最近时间、通知与回复计数）、测试（弹测试卡，插件停用时禁用）。
- 配对（双向确认，无需输入配对码，请求/邀请 120 秒过期）：
  - **手机发起**：手机发现电脑后点选 → `POST /v1/pair/request {deviceId, deviceName}` 创建待确认请求；主窗全局 `MobilePairingPrompt`（挂在 `MainShell`）每秒轮询 `get_mobile_pair_requests`，弹出「手机请求配对」→ `respond_mobile_pair_request(requestId, approve)` 允许/拒绝；手机轮询 `GET /v1/pair/request/<id>` 拿 `pending/approved(token,desktopName,port)/rejected`。允许时登记设备。
  - **电脑发起**：设置页「搜索手机」调 `discover_mobile_phones`（UDP 广播 `catrace-phone-discover` 收手机应答 `catrace-mobile-app`）→ 点手机调 `send_mobile_pair_invite(deviceId, deviceName)` 存邀请；手机配对页轮询 `GET /v1/pair/invite?deviceId=`，弹出请求后 `POST /v1/pair/invite/confirm`（或 `/reject`）换令牌并登记设备。
- 发现：`mobile_bridge.rs` 后台线程监听 UDP `0.0.0.0:26528`；收到含 `catrace-mobile-discover` 的广播且插件启用时，单播回复 `{service:"catrace-mobile-bridge",version:1,name,port,pairing:true}`。插件停用时不回复。`discover_phones` 从临时 UDP 端口向 `255.255.255.255:26528` 与各网卡广播地址发 `catrace-phone-discover`。
- 后台：`src-tauri/src/mobile_bridge.rs` 在插件启用时监听 `0.0.0.0:26527`（可改），启动日志标签 `mobile-bridge`。配置项：`enabled`、`port`、`token`、`desktop_name`；首次启动没有 token 时生成 64 位 hex 并写回 `plugin_config:mobile`。
- 事件：手机通知发布为内置事件 `event_type = mobile.notification`、`kind = mobile`（保留 kind，外部插件不能冒用）；回复失败发布 `mobile.reply_failed` 警告卡。事件经 `EventBus` 走 Toast 窗渲染。
- 卡片：`src/components/MobileToastCard.tsx`。可回复（`replyable`）卡片 `sticky=true` 不自动消失；不可回复卡片 8 秒自动收起并显示进度条。回复走 Tauri 命令 `reply_mobile_bridge(eventId, text)`；成功后显示「已发送回复」并在 500ms 后 `onClose()`，失败停留显示错误可重试。回复失败回传由 `mobile.reply_failed` 警告卡呈现，无回复输入框。
- 活跃：手机 `presence` 的 `screenOn=true` 立即记一次来源观测；只要有设备亮屏且插件启用，后台 ticker 每 30 秒再报一次，跨分钟不漏；全部熄屏、插件停用或禁用即停（不把离线当休息）。来源写为 `plugin.mobile.phone`，复用 `activity.rs` 的 `plugin.*` 正向证据融合规则。
- 设备快照（id/name/最近时间）存 SQLite settings `mobile_devices`；屏幕状态只在内存，宿主重启或插件重开后显示未知直到手机下一次 `presence`。

## 协议（与 Android 端 docs/protocol.md 一致）

手机只做出站 HTTP，全部业务请求带 `Authorization: Bearer <配对令牌>`：

| 端点 | 说明 |
|---|---|
| `POST /v1/pair/request` | 手机发起配对请求（不需 Bearer）：`{deviceId, deviceName}` → `{ok, requestId, desktopName}` |
| `GET /v1/pair/request/<id>` | 手机查询请求状态：`pending` / `approved(token, desktopName, port)` / `rejected`；过期 404 |
| `GET /v1/pair/invite?deviceId=` | 手机查询电脑发起的邀请：`{ok, invite: null \| {id, desktopName}}` |
| `POST /v1/pair/invite/confirm` | 手机允许电脑发起：`{inviteId, deviceId, deviceName}` → `{ok, token, desktopName, port}`；过期 401 |
| `POST /v1/pair/invite/reject` | 手机拒绝电脑发起：`{inviteId, deviceId}` → `{ok:true}` |
| `GET /v1/ping` | 配对校验，返回 `{ok, service:"catrace-mobile-bridge", version:1, name}` |
| `POST /v1/mobile/events` | `presence` / `notification` / `reply-result` 上报 |
| `GET /v1/mobile/commands?deviceId=&wait=` | 长轮询命令（`wait` 0–25 秒），返回 `{commands:[{id, kind:"reply", channel, replyKey?, to?, text}]}` |

配对链接：`catrace://pair?url=http%3A%2F%2F<ip>%3A<port>&token=<token>&name=<电脑名>`。本机 IPv4 用 `if-addrs` 枚举并按 192.168 / 10 / 172.16 排序（避免代理虚拟网卡排在前面）；无局域网地址时回退 127.0.0.1 并提示。

### 回复目标与短信兜底

- 通知 `canReply=true` 且有 `replyKey` → 通道 `notification`，手机优先走通知 RemoteInput 直回；通知消失时由手机回传失败。
- 已知短信包名（`com.android.mms` / Google Messages 等）且标题像电话号码（`is_likely_sms_number`）→ 通道 `sms`，`to` 取标题；手机先试 RemoteInput，失败再用 `SmsManager` 直接发短信。联系人姓名不当作收件人。
- 宿主发布时把 `event_id → {deviceId, channel, replyKey, to}` 记入内存表（上限 200）；`reply_mobile_bridge` 取出后入队，同一卡片重复回复返回「这条通知已失效，无法回复」。

## 配置、持久化与命令

- `plugin_config:mobile`：`{ enabled, port, token, desktop_name }`（`BridgeInner` 通过 `MobileConfigStore` trait 读写，生产实现 `TauriConfigStore` 走 `plugin_config`，测试用内存实现）。
- SQLite settings：`mobile_devices`（设备快照，非配置）。
- Tauri 命令：`get_mobile_bridge_status`、`set_mobile_bridge_enabled(enabled)`、`update_mobile_bridge_config(port, desktopName)`、`rotate_mobile_bridge_token`、`send_mobile_bridge_test`、`reply_mobile_bridge(eventId, text)`、`discover_mobile_phones`、`send_mobile_pair_invite(deviceId, deviceName)`、`get_mobile_pair_requests`、`respond_mobile_pair_request(requestId, approve)`。
- 改端口：插件启用时先停旧监听再绑新端口；绑定失败保持关闭并把 `listen_error` 返回给设置页（改回可用端口保存即可恢复）。改电脑名不重启监听。令牌轮换立即生效并写回配置。

## 涉及文件

- `src-tauri/src/mobile_bridge.rs` — HTTP 桥、命令队列/Condvar 长轮询、设备状态、活跃 ticker、回复目标表、配置存储 trait、Tauri 命令、Rust 测试
- `src-tauri/src/lib.rs` — `mod`、setup 构建并 `manage` 桥状态、命令注册
- `src-tauri/src/plugins.rs` / `event_http.rs` — 保留 kind 增加 `mobile`
- `src/api/tauri.ts` — 类型与命令封装
- `src/app/windows/toast/toastCard.ts` / `busEvents.ts` / `controller.ts` — `mobile` 进入内置卡片通路（保留 `busEvent`、sticky 不自动关、`auto_hide_ms` 解析）
- `src/app/windows/ReminderToast.tsx` — `mobile` 分支挂 `MobileToastCard`
- `src/components/MobileToastCard.tsx` / `.css` — 通知卡与回复交互
- `src/app/pages/Plugins.tsx`、`src/app/pages/plugins/PluginCenter.tsx`（通用 `builtins` 数组）、`src/app/pages/plugins/MobileSettings.tsx`、`src/app/pages/plugins.css`、`src/i18n/locales/*` — 内置插件入口与设置面板
- `src/components/MobilePairingPrompt.tsx`（挂 `MainShell`）— 全局轮询手机配对请求并弹确认框

## 验证

- `cargo test --manifest-path src-tauri/Cargo.toml --lib mobile_bridge`：13 项（事件归一、短信号码判断、配对链接编码、鉴权、队列 FIFO/定向、真实 TCP 请求的 ping/presence 活跃 ticker 启停/通知卡片/长轮询回复/失败卡、改端口/轮换令牌/测试卡、非法请求、token 自动生成持久化、插件启停停/启监听与活跃上报、UDP 发现应答与停用静默、手机发起请求的允许/拒绝、电脑发起邀请的确认/拒绝）。
- `pnpm test`：130 项（含 `MobileToastCard` 回复/失败/警告卡、`mobile` 事件路由、sticky 不自动关闭、插件页内置插件设置加载）。
- `pnpm typecheck`、`pnpm build`、`cargo check` 通过。
- 未做的验证：真实 Catrace 窗口里的卡片/设置页视觉与 Android 真机实连（按仓库规则未自动起 dev server）。

## 已知边界

- 明文 HTTP，仅可信局域网；令牌等同配对凭证，不要暴露公网。
- 发现依赖 UDP 广播（端口 26528），部分路由器/AP 隔离会拦截；配对链接和手动地址+令牌仍作为兜底保留。
- 手机端发起或接收配对请求都要求手机 App 打开（配对页在前台）；电脑端确认要求主窗进程在跑（`MobilePairingPrompt` 挂在主窗 `MainShell`）。
- 手机屏幕亮灭只在切换/手机服务启动时上报，不心跳；宿主重启或插件重开后到下一次切换前屏幕状态显示未知。
- 回复是否真正送达取决于手机端执行结果；短信由手机默认 SIM 发出。
