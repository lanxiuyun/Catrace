# 插件来源上报：`plugin.activity.observe`

Catrace 的分钟记录先记「哪个来源捕获到了什么」，再由宿主融合成 `records.is_active`。插件只上报来源观测，不直接写最终活跃结果。

## 用法

```js
await plugin.activity.observe({
  source: 'phone',
  active: true,
})
```

- `source`：来源短名，1–32 字符，只允许字母、数字、`.`、`-`、`_`；宿主存为 `plugin.<插件 id>.<source>`。
- `active`：这一分钟是否有正向证据。`true` = 捕获到人在使用设备；`false` = 捕获到了，但没有正向证据。
- `at`：可选，unix 秒；默认当前时间。宿主按分钟末对齐到 `records.timestamp`，只接受最近 3 分钟，拒绝超过当前时间 5 秒以上的未来时间。
- 没调用 = 这一分钟该来源没有捕获到。插件崩溃或断网后，下个分钟不会继续沿用上一次的 `active`。

## 融合规则

- 多个插件 / 多个设备：任一 `plugin.*` 来源 `active=1`，这一分钟就是活跃。
- 插件 `active=0` 不会压掉其他来源的活跃。
- 外部来源不能压掉全屏休息；`host.fullscreen` 仍是强制休息 gate。
- 同一分钟同一来源重复上报是单调的：一旦写过 `active=1`，后面的 `active=0` 不会把它改回去。

## 迟到与历史

- 当前分钟上报在 settle 时被融合。
- 上一分钟或更早的迟到上报会更新 `activity_sources` 并重算 `records.is_active`，只修历史统计；如果该分钟原本没有记录，会补一条 `process_name=unknown` 的记录。
- 迟到数据不会重新执行久坐提醒判定，避免已经弹过的提醒被补发或撤销。

## Sidecar

sidecar 可用同一份 JSONL 协议：

```json
{"v":1,"op":"activity.observe","requestId":"a1","source":"phone","active":true}
```

宿主从 sidecar 进程绑定推导插件身份，不接受消息自报 `pluginId`。

## 对应代码

| 层 | 位置 |
|---|---|
| 来源表与重算 | `src-tauri/src/db.rs` |
| 融合与分钟对齐 | `src-tauri/src/activity.rs` |
| WebView 命令 | `src-tauri/src/plugin_api/events.rs` |
| Sidecar op | `src-tauri/src/plugin_sidecar.rs` |
| JS facade | `src/plugins/pluginApi.ts` |

## 不要做

- 不要让插件直接写 `records.is_active`；最终结果只由宿主融合。
- 不要把「没收到心跳」当成休息，也不要为离线设备补一个 `active=0`。
- 不要在插件的每一帧 / 每一次触摸都写库；按分钟聚合后上报。
