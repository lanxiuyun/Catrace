# 插件查询活跃：`getMinute` 与 `getNow`

插件查询活跃状态有两个不同口径，不能混用。

## 用法

```js
const minute = await plugin.activity.getMinute()
const now = await plugin.activity.getNow()
```

- `getMinute()`：当前分钟按最终记录规则融合的结果。本地输入必须累计达到 15 秒；包含当前分钟的媒体、屏幕和插件来源；全屏休息累计达到 15 秒后才强制休息。正常结算前也能查询，按调用瞬间计算。
- `getNow()`：这台电脑此刻是否正在使用。本地输入由每 2 秒一次的 idle 采样判断，最后一次活跃样本在 3 秒内有效；同时使用最近一次分钟结算的媒体快照、当前屏幕状态和当前全屏窗口（打开即判定休息）；不等待 15 秒阈值，也不使用分钟级外部插件来源。
- 旧 `plugin.activity.get()` 保留为 `getMinute()` 的兼容别名；新代码应明确调用 `getMinute()` 或 `getNow()`。外部插件里「仅在使用电脑时提醒 / 仅在使用电脑时推送 / 回来后提醒」属于此刻门控，应调用 `getNow()`（兼容旧宿主时先判断 `getNow` 是否存在再退回 `get`）；宿主手机桥的 `only_push_when_active` 也使用同一 `now_active_at` 口径。
- 返回快照字段相同：`active`、`activeSeconds`（当前分钟累计活跃秒数）、`count`（兼容别名）、`mediaActive`、`fullscreenActive`。差异只在 `active` 的判定口径。

## Sidecar

sidecar 使用同一套语义：

```json
{"v":1,"op":"activity.get_minute","requestId":"a1"}
{"v":1,"op":"activity.get_now","requestId":"a2"}
```

- `activity.get_minute`：返回 `{ active, at }`，对应分钟融合口径。
- `activity.get_now`：返回 `{ active, at }`，对应本机此刻口径。
- `activity.get` 保留为 `activity.get_minute` 的兼容别名。
- `at` 均为毫秒时间戳；三个 op 都要求插件已安装且启用，身份来自 sidecar 进程绑定。

## 对应代码

| 层 | 位置 |
|---|---|
| 活跃判定函数 | `src-tauri/src/activity.rs` |
| 最近输入样本 | `src-tauri/src/signal.rs` |
| WebView 命令 | `src-tauri/src/plugin_api/events.rs` |
| Sidecar op | `src-tauri/src/plugin_sidecar.rs` |
| JS facade | `src/plugins/pluginApi.ts` |

## 不要做

- 不要用 `getNow()` 判断分钟记录或久坐统计；分钟结果只认 `getMinute()` 与结算规则。
- 不要用 `getMinute()` 做“此刻在座/离开”的即时门控。
- 外部插件来源是分钟粒度证据，不能由 `getNow()` 伪装成即时信号。
- 媒体 `mediaActive` 目前取最近一次分钟结算的快照，不是独立的即时音频枚举。
