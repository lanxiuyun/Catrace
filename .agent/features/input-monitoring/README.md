# 系统空闲

活跃判定默认读系统空闲时间：Windows `GetLastInputInfo`、macOS `CGEventSourceSecondsSinceLastEventType`、Linux X11 `XScreenSaverQueryInfo` / GNOME Wayland `Mutter.IdleMonitor.GetIdletime`。每 2 秒采样一次，命中一次记 2 秒，分钟累计 `>=15` 秒判活跃（2 秒粒度实际是 16 秒）。不再常驻轮询键鼠。

## 屏幕状态模式

设置 → 活跃判定方式 →「用屏幕状态判定活跃」，默认关闭。开启后，只有未锁屏且亮屏才判活跃，锁屏或熄屏均判休息，覆盖输入/媒体判断；全屏休息提醒每分钟累计达到 15 秒时优先算休息。设置只展示开关，不展示亮屏/熄屏状态标签。

- Linux 与 Windows 支持；macOS 等其他平台沿用系统通知转发的交互：开关置灰，显示「当前平台不支持」。
- Windows 通过 WTS `WTSSessionInfoEx` 读取当前会话是否锁屏，通过 `GUID_CONSOLE_DISPLAY_STATE` 的 `WM_POWERBROADCAST` 通知缓存显示器开关状态。隐藏消息窗只用于接收电源通知，关闭模式后销毁。
- 锁屏状态读取当前桌面已运行的 `org.freedesktop.ScreenSaver` 或 GNOME ScreenShield/ScreenSaver 的 `GetActive`，禁止自动启动未运行的屏保服务。X11 读取 DPMS；GNOME Wayland 读取 Mutter 的 `PowerSaveMode`。其他 Wayland 桌面暂不能读取显示器电源状态，不能用 Xwayland 虚拟屏幕推断物理显示器状态。
- 开启时由独立线程每 2 秒采样，不持有活跃状态锁执行系统调用；关闭后停止采样。任一信号明确表示锁屏或熄屏，就判休息，即使另一信号读取失败；只有两个信号都明确表示未锁屏且亮屏才判活跃。无法确定或样本超过 10 秒时退回系统 idle/媒体判定，设置显示降级说明。
- 核心业务开关 `screen_active_enabled`（沿用原亮屏模式 key） 保存在现有 SQLite settings 表；启动恢复，修改立即生效。关闭不改动原有媒体设置。
- 分钟结算、休息计时卡片、插件两套 API、sidecar 和调试状态都使用相同的屏幕优先级。屏幕状态单独传递，不伪装成系统输入或媒体播放，不改变 Signal 原始采集数据。
- `src-tauri/src/activity.rs` 定义统一判定和带有效期的屏幕快照；`src-tauri/src/screen_activity/` 提供平台检测、开关命令和后台采样。

## 多来源活跃融合

`records.is_active` 不再只由键鼠 / 媒体 / 屏幕直接算出，而是从分钟级来源表融合：

- `activity_sources(timestamp, source, active, observed_at)`：一行代表该来源这一分钟捕获到了数据；`active=1` 表示有正向证据，`active=0` 表示捕获到了但没有活跃证据。
- 本地结算写 `input`、`media`、`screen`；全屏休息窗每 2 秒现场检查是否存在并累计本分钟秒数，累计达到 15 秒才写 `host.fullscreen` gate；外部插件写 `plugin.<插件 id>.<来源名>`。
- 融合规则：插件正向来源任一为 1 → 活跃；否则沿用 `screen ?? input || media`；`host.fullscreen` 始终强制休息。
- 没有来源行 = 这一分钟没有采集到，不是“明确无活动”；idle 读取失败、媒体检测不可用或失败时不写对应来源。应用未启动或采集不可用留下的无记录分钟，提醒历史查询会按连续休息统计；当前休息计时仍只认真实记录，不把未运行期间补成休息。迟到来源只重算 `records` 历史，不重放久坐提醒。
- 外部来源入口是 `plugin.activity.observe`，详见 [插件来源上报](../plugin-center/plugin-activity-observe-来源上报.md)。
- 插件查询当前分钟用 `plugin.activity.getMinute`（>=15 秒并融合全部来源），查询本机此刻是否在使用用 `plugin.activity.getNow`；旧 `get` 是 `getMinute` 的兼容别名。详见 [活跃查询](../plugin-center/plugin-activity-getMinute-与-getNow.md)。

> 采样实现下沉到 `src-tauri/src/signal.rs`。
> `ActivityState.active_seconds` 是当前分钟活跃秒数；2 秒 idle 采样命中一次 +2 秒。
> `ActivityState.fullscreen_seconds` 是当前分钟全屏休息窗累计存在的秒数；每 2 秒现场查窗口存在性，达到 15 秒结算时写 `host.fullscreen`。
> [signal-collection-schema-and-privacy.md](../../architecture/desktop-event-os/signal-collection-schema-and-privacy.md)。

## 涉及文件

- `src-tauri/src/signal.rs` — 系统 idle / 前台
- `src-tauri/src/lib.rs` — `ActivityState`、settle、分钟结算
- `src-tauri/src/reminder_toast.rs` — 仅用 `DeviceQuery::get_mouse()` 获取屏幕尺寸计算 Toast 窗口位置

## 鼠标采样

默认不采集鼠标位移；Windows/macOS/Linux 的 idle 模式都不读取鼠标坐标。

## macOS 权限

- 活跃判定使用 `CGEventSourceSecondsSinceLastEventType`，不需要辅助功能权限；更新替换 bundle 后也不会因为 TCC 重置而整天休息。
- 不弹授权横幅、设置页也不展示授权行。

## 子文档

- [macos-无辅助功能权限时用系统空闲秒数兜底忙闲.md](macos-无辅助功能权限时用系统空闲秒数兜底忙闲.md) — 旧版 fallback 的历史记录；现行活跃判定已直接使用系统 idle
- 轮询粒度必须自管：见 [2026-07-20-idle-cpu-过高-device-events-百分之一百微秒轮询.md](../../bugs/2026-07-20-idle-cpu-过高-device-events-百分之一百微秒轮询.md)
