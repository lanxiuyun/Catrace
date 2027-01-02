# Catrace Link（内置插件）

宿主内置插件（id `mobile`，与久坐提醒同一层级）：和 Android 端 **Catrace Link**（独立仓库 `Catrace-Mobile`）配对后，手机的新通知弹成桌面卡片并可在电脑上直接回复；手机亮屏时间计入宿主活跃；多台电脑/手机/平板之间按 `deviceId` 双向同步逐分钟活跃记录并由手机中转，合并成「人的活跃记录」。

> 不是外部插件（不走插件中心仓库安装），也不用 Node sidecar。入口在「功能插件」页，由插件中心开关启停，配置保存在 `plugin_config:mobile`。

## 入口与行为

- 入口：**功能插件 → Catrace Link**（内置插件列表项，`PluginCenter` 通过 `builtins` 数组同时承载久坐提醒与 Catrace Link）。详情页由 `src/app/pages/plugins/MobileSettings.tsx` 渲染，使用宿主 `SettingsCard` / `SettingsCardRow`。系统设置页不包含 Catrace Link 卡片。
- 启停：插件中心开关调用 `set_mobile_bridge_enabled`，持久化 `plugin_config:mobile.enabled`（默认 `true`）。关闭时停止监听、清除手机屏幕状态并停活跃上报；重新打开时按当前端口重新监听。
- 设置页内容：对齐 SmsForwarder 通知插件的卡片体验，去掉 Webhook 式配对教程与常驻大表单。
  - 设备：服务状态/刷新、附近设备搜索与发起配对、已配对设备（在线/屏幕亮灭/最近时间）、测试通知。设置页每 2 秒轮询状态，手机确认邀请后自动清掉等待提示并刷新设备列表；邀请 120 秒过期也会自动提示。
  - 通知规则：卡片停留时间（秒，0=不自动关）、仅在使用电脑时提醒、屏蔽的应用、屏蔽的标题、聊天小窗应用、清空聊天记录。
  - 测试：弹测试卡（插件停用时禁用）。
  - 高级（常驻显示）：电脑名称、监听端口与保存、配对令牌显示/复制/重新生成、按本机 IPv4 生成的配对链接与复制兜底。
- 配对（双向确认，无需输入配对码，请求/邀请 120 秒过期）：
  - **手机发起**：手机发现电脑后点选 → `POST /v1/pair/request {deviceId, deviceName}` 创建待确认请求；主窗全局 `MobilePairingPrompt`（挂在 `MainShell`）每秒轮询 `get_mobile_pair_requests`，弹出「手机请求配对」→ `respond_mobile_pair_request(requestId, approve)` 允许/拒绝；手机轮询 `GET /v1/pair/request/<id>` 拿 `pending/approved(token,desktopName,port)/rejected`。允许时登记设备。
  - **电脑发起**：设置页「搜索手机」调 `discover_mobile_phones`（UDP 广播 `catrace-phone-discover` 收手机应答 `catrace-mobile-app`）→ 点手机调 `send_mobile_pair_invite(deviceId, deviceName)` 存邀请；手机配对页轮询 `GET /v1/pair/invite?deviceId=`，弹出请求后 `POST /v1/pair/invite/confirm`（或 `/reject`）换令牌并登记设备。
- 发现：`mobile_bridge.rs` 后台线程监听 UDP `0.0.0.0:26528`；收到含 `catrace-mobile-discover` 的广播且插件启用时，单播回复 `{service:"catrace-mobile-bridge",version:1,name,port,pairing:true}`。插件停用时不回复。`discover_phones` 从临时 UDP 端口向 `255.255.255.255:26528` 与各网卡广播地址发 `catrace-phone-discover`。
- 后台：`src-tauri/src/mobile_bridge.rs` 在插件启用时监听 `0.0.0.0:26527`（可改），启动日志标签 `mobile-bridge`。配置项：`enabled`、`port`、`token`、`desktop_name`、`card_duration_sec`（默认 10，0=不自动关，非零下限 3、上限 600）、`only_push_when_active`、`chat_apps`（默认 `["微信","QQ"]`）、`blocked_apps`、`blocked_titles`；首次启动没有 token 时生成 64 位 hex 并写回 `plugin_config:mobile`。
- 事件：手机通知发布为内置事件 `event_type = mobile.notification`、`kind = mobile`（保留 kind，外部插件不能冒用）；回复失败发布 `mobile.reply_failed` 警告卡。事件经 `EventBus` 走 Toast 窗渲染；`bus_publisher` 使用 `upsert_by_dedupe_key`，同一会话或同一通知更新时原地刷新卡片。
- 卡片：`src/components/MobileToastCard.tsx`。视觉结构对齐 SmsForwarder 通知卡片（App 头像、类型标签、时间行、绿色进度条、OTP chip、会话气泡、底部复制/屏蔽动作；屏蔽按钮需 5 秒内二次点击确认）；本卡额外保留回复输入框。
  - 头部按 App 首字生成色块标识 + App 名 + 设备名；可回复（`replyable`）卡片 `sticky=true` 不自动消失；普通不可回复卡片按 `card_duration_sec` 自动收起并显示进度条（默认 10 秒，0=不自动关）。回复走 Tauri 命令 `reply_mobile_bridge(eventId, text)`；成功后显示「已发送回复」并在 500ms 后 `onClose()`，失败停留显示错误可重试。回复失败回传由 `mobile.reply_failed` 警告卡呈现，无回复输入框。
  - 验证码短卡：`extract_otp` 识别「验证码 / 校验码 / 动态码 / OTP」等关键词附近的 4–8 位数字（正文优先，标题含关键词时可取正文独立数字），`notice_kind="otp"`、`payload.otp`；卡片突出显示验证码并提供「复制验证码」，不显示回复输入框，自动隐藏仍按 `card_duration_sec`（0 则 sticky）。
  - 聊天小窗：命中 `chat_apps`（按应用名或包名）且非验证码的通知按 `device_id + package_name + title` 合并为同一线程，`dedupe_key=mobile:thread:<device>:<package>:<title>`、`notice_kind="chat"`；后台上报消息追加到 SQLite settings `mobile_chat_threads`（每线程上限 200 条、最多 50 个线程；按通知 id 去重），payload 带最近 20 条 `messages`、`thread_key`、`thread_count`、`has_more`；卡片渲染气泡与 5 分钟时间分隔，往上滚或点「加载更早消息」调 `get_mobile_thread_messages(threadKey, beforeId, limit)` 分页加载本机历史；最新消息可回复时保留回复输入框。
  - 屏蔽过滤：发布前按 `blocked_apps`（应用名/包名，忽略大小写）与 `blocked_titles`（标题包含关键词）丢弃通知；卡片底部提供「屏蔽此应用」「屏蔽这个标题」动作，调用 `block_mobile_app` / `block_mobile_title` 持久化并关闭当前卡片（测试卡不显示）。
  - 仅在使用电脑时提醒：`only_push_when_active=true` 且本机此刻不活跃时，通知进入内存队列（不发布卡片）；后台 flusher 每 300ms 及设置保存时检查，电脑恢复此刻活跃或关闭该选项后按序补推。此刻活跃与插件 `getNow()` 同一口径（`now_active_at`：最近一次 2 秒 idle 活跃样本 3 秒内有效，再结合最近一次分钟结算的媒体快照、当前屏幕状态与当前全屏休息窗口），不再用「当前分钟累计活跃秒数 > 0」代替，避免这一分钟前段活跃、后段离开时误判为在座。
- 活跃（实时）：手机 `presence` 的 `screenOn=true` 立即记一次来源观测；只要有设备亮屏且插件启用，后台 ticker 每 30 秒再报一次，跨分钟不漏；全部熄屏、插件停用或禁用即停（不把离线当休息）。来源写为 `plugin.mobile.phone`，复用 `activity.rs` 的 `plugin.*` 正向证据融合规则。
- 活跃（跨设备同步）：每台设备都有稳定 `deviceId`（电脑首次启动生成 `desktop-<uuid>` 存 SQLite settings `device_id`，手机为 `android-<ANDROID_ID>`）。`records` 表主键为 `(timestamp, device_id)`，本机原始记录永久保留、对端记录按 `deviceId` 存同一张表；`merged_records` 视图按分钟 `MAX(is_active) GROUP BY timestamp` 活跃取或（有行=已知，`1`=活跃，`0`=休息，无行=未知）。宿主活跃/休息计数、时间段查询、热力图、休息提醒判断与 `get_app_stats` 以外的记录读取统一走合并视图；进程统计只看本机。同步走 `POST /v1/activity/sync`：手机发来最近 7 天各设备「已知/活跃」位图（每天 UTC 1440 位 = 180 字节 ×2，Base64），宿主导入非本机 `deviceId` 的行（同分钟同设备活跃单调取或），返回窗口内全部设备记录；手机/平板保留最近 7 天并对所有可达已配对电脑同步，宿主侧对端记录超出 7 天窗口自动清理（本机行保留）。旧库启动时自动迁移到 `(timestamp, device_id)` 结构。电脑端 UI 不区分数据来源，读到的就是合并后的「人的活跃记录」。
- 设备快照（id/name/最近时间）存 SQLite settings `mobile_devices`；屏幕状态只在内存，宿主重启或插件重开后显示未知直到手机下一次 `presence`。设备以 `deviceId` 为唯一键，不按显示名合并同名设备；设置页可为过期的旧记录提供「移除」（`remove_mobile_device`）；同步请求也会刷新该设备的最近时间。

## 协议（与 Android 端 docs/protocol.md 一致）

手机只做出站 HTTP，全部业务请求带 `Authorization: Bearer <配对令牌>`：

| 端点 | 说明 |
|---|---|
| `POST /v1/pair/request` | 手机发起配对请求（不需 Bearer）：`{deviceId, deviceName}` → `{ok, requestId, desktopName}` |
| `GET /v1/pair/request/<id>` | 手机查询请求状态：`pending` / `approved(token, desktopName, deviceId, port)` / `rejected`；过期 404 |
| `GET /v1/pair/invite?deviceId=` | 手机查询电脑发起的邀请：`{ok, invite: null \| {id, desktopName}}` |
| `POST /v1/pair/invite/confirm` | 手机允许电脑发起：`{inviteId, deviceId, deviceName}` → `{ok, token, desktopName, deviceId, port}`；过期 401 |
| `POST /v1/pair/invite/reject` | 手机拒绝电脑发起：`{inviteId, deviceId}` → `{ok:true}` |
| `GET /v1/ping` | 配对校验，返回 `{ok, service:"catrace-mobile-bridge", version:1, name, deviceId}` |
| `POST /v1/mobile/events` | `presence` / `notification` / `reply-result` 上报 |
| `GET /v1/mobile/commands?deviceId=&wait=` | 长轮询命令（`wait` 0–25 秒），返回 `{commands:[{id, kind:"reply", channel, replyKey?, to?, text}]}` |
| `POST /v1/activity/sync` | 活跃记录双向同步：请求 `{deviceId, deviceName, records:[{deviceId, days:{"YYYY-MM-DD":{known,active}}}]}`（最近 7 天位图）→ `{ok, deviceId, records:[...]}`（窗口内全部设备记录）；导入非本机设备行，返回前清理 7 天外对端行 |

配对链接：`catrace://pair?url=http%3A%2F%2F<ip>%3A<port>&token=<token>&name=<电脑名>`。本机 IPv4 用 `if-addrs` 枚举并按 192.168 / 10 / 172.16 排序（避免代理虚拟网卡排在前面）；无局域网地址时回退 127.0.0.1 并提示。

### 回复目标与短信兜底

- 通知 `canReply=true` 且有 `replyKey` → 通道 `notification`，手机优先走通知 RemoteInput 直回；通知消失时由手机回传失败。
- 已知短信包名（`com.android.mms` / Google Messages 等）且标题像电话号码（`is_likely_sms_number`）→ 通道 `sms`，`to` 取标题；手机先试 RemoteInput，失败再用 `SmsManager` 直接发短信。联系人姓名不当作收件人。
- 宿主发布时把 `event_id → {deviceId, channel, replyKey, to}` 记入内存表（上限 200）；`reply_mobile_bridge` 取出后入队，同一卡片重复回复返回「这条通知已失效，无法回复」。

## 配置、持久化与命令

- `plugin_config:mobile`：`{ enabled, port, token, desktop_name, card_duration_sec, only_push_when_active, chat_apps, blocked_apps, blocked_titles }`（`BridgeInner` 通过 `MobileConfigStore` trait 读写，生产实现 `TauriConfigStore` 走 `plugin_config`，测试用内存实现；新增字段均有 serde 默认，兼容旧配置）。
- SQLite settings：`mobile_devices`（设备快照，非配置）、`mobile_chat_threads`（聊天小窗历史 `{ threads: [...] }`）。
- Tauri 命令：`get_mobile_bridge_status`、`set_mobile_bridge_enabled(enabled)`、`update_mobile_bridge_config(port, desktopName)`、`update_mobile_notification_settings(settings)`、`block_mobile_app(appName, packageName)`、`block_mobile_title(title)`、`clear_mobile_chat_history()`、`get_mobile_thread_messages(threadKey, beforeId, limit)`、`rotate_mobile_bridge_token`、`send_mobile_bridge_test`、`reply_mobile_bridge(eventId, text)`、`discover_mobile_phones`、`send_mobile_pair_invite(deviceId, deviceName)`、`get_mobile_pair_requests`、`respond_mobile_pair_request(requestId, approve)`。
- 改端口：插件启用时先停旧监听再绑新端口；绑定失败保持关闭并把 `listen_error` 返回给设置页（改回可用端口保存即可恢复）。改电脑名不重启监听。令牌轮换立即生效并写回配置。

## 涉及文件

- `src-tauri/src/mobile_bridge.rs` — HTTP 桥、命令队列/Condvar 长轮询、设备状态、活跃 ticker、`/v1/activity/sync` 与 7 天位图编解码、回复目标表、配置存储 trait、Tauri 命令、Rust 测试
- `src-tauri/src/db.rs` — `records` 表 `(timestamp, device_id)` 迁移与 `merged_records` 合并视图、对端记录 upsert/窗口清理、读取查询切合并视图与自设备 ID 生成
- `src-tauri/src/lib.rs` — `mod`、setup 构建并 `manage` 桥状态（传入 `ActivityState` 活跃探针）、命令注册
- `src-tauri/src/plugins.rs` / `event_http.rs` — 保留 kind 增加 `mobile`
- `src/api/tauri.ts` — 类型与命令封装
- `src/app/windows/toast/toastCard.ts` / `busEvents.ts` / `controller.ts` — `mobile` 进入内置卡片通路（保留 `busEvent`、sticky 不自动关、`auto_hide_ms` 解析）
- `src/app/windows/ReminderToast.tsx` — `mobile` 分支挂 `MobileToastCard`
- `src/components/MobileToastCard.tsx` / `.css` — 通知卡（应用色块、验证码复制、聊天小窗、回复与屏蔽动作）
- `src/app/pages/Plugins.tsx`、`src/app/pages/plugins/PluginCenter.tsx`（通用 `builtins` 数组）、`src/app/pages/plugins/MobileSettings.tsx`、`src/app/pages/plugins.css`、`src/i18n/locales/*` — 内置插件入口与设置面板
- `src/components/MobilePairingPrompt.tsx`（挂 `MainShell`）— 全局轮询手机配对请求并弹确认框

## 验证

- `cargo test --manifest-path src-tauri/Cargo.toml --lib mobile_bridge`：21 项（含验证码提取、通知规则/屏蔽/卡片时长/仅活跃暂存补推、聊天会话合并与历史分页/清空、线程历史 SQLite 重载、旧客户端发现应答兼容、同名不同 id 设备保留及移除记录、活跃位图编解码与窗口裁剪、`/v1/activity/sync` 合并/回传/鉴权）。
- `cargo test --manifest-path src-tauri/Cargo.toml --lib db::tests`：28 项（含旧 `records` 表迁移、`merged_records` 跨设备活跃取或、进程统计仅本机、对端记录单调导入与窗口清理）。
- `pnpm test`：133 项（含 `MobileToastCard` 回复/失败/警告卡、验证码复制、聊天小窗与加载历史、屏蔽动作、`mobile` 事件路由、sticky 不自动关闭、插件页内置插件设置加载）。
- `pnpm typecheck`、`pnpm build`、`cargo check` 通过。
- 未做的验证：真实 Catrace 窗口里的卡片/设置页视觉与 Android 真机实连（按仓库规则未自动起 dev server）。

## 已知边界

- 明文 HTTP，仅可信局域网；令牌等同配对凭证，不要暴露公网。
- 发现依赖 UDP 广播（端口 26528），部分路由器/AP 隔离会拦截；配对链接和手动地址+令牌仍作为兜底保留。
- 手机端发起或接收配对请求都要求手机 App 打开（配对页在前台）；电脑端确认要求主窗进程在跑（`MobilePairingPrompt` 挂在主窗 `MainShell`）。
- 手机屏幕亮灭只在切换/手机服务启动时上报，不心跳；宿主重启或插件重开后到下一次切换前屏幕状态显示未知。
- 跨设备活跃同步依赖手机/平板后台服务运行：服务没开或手机被杀后台的时段是未知，不是休息；手机本地只保留最近 7 天分钟记录（含同步来的对端记录），宿主本机原始记录永久保留、对端记录保留最近 7 天。同步走明文局域网 HTTP + 配对令牌，时钟偏差只容忍分钟级；手机端自己记录亮屏累计 ≥ 15 秒才算该分钟活跃。
- 多台电脑/手机/平板按 `deviceId` 互相同步并中转（如公司电脑 → 手机 → 家里电脑），没有全连接要求；手机端每次同步会把已知设备记录发给所有可达的已配对电脑。
- 回复是否真正送达取决于手机端执行结果；短信由手机默认 SIM 发出。
- 聊天小窗按「设备 + 包名 + 通知标题」归并，不解析群聊内发言人；每线程保留最近 200 条、最多 50 个线程；清空聊天记录只清本机历史，不删除当前已弹出的卡片。
- 屏蔽规则在宿主发布前生效：通知直接丢弃，不写入聊天历史也不增加转发计数（设备最近时间仍会更新）。仅活跃队列在内存中，宿主重启会丢失尚未补推的通知。
