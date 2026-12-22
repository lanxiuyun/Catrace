# settle 按分钟累计全屏窗口存在时间，不维护 fullscreen_active 开关

全屏提醒弹出期间，这一分钟应记休息（键鼠不算活跃）。事实来源只能是 **`reminder-fullscreen-*` 窗口是否真的存在**，不能靠打开/关闭事件维护一份会分叉的 flag。

## 现行行为

- 后台每 2 秒现场检查 `window_manager::is_fullscreen_reminder_open()`，窗口存在就把当前分钟的 `ActivityState.fullscreen_seconds` 加 2 秒（上限 60 秒）。
- settle 时取出并清零本分钟累计值；累计达到 15 秒才写 `host.fullscreen` 来源，整分钟按强制休息融合。
- 窗口在分钟中途打开又关闭，会按实际存在的时间参与判断：不足 15 秒不压掉本分钟其他来源，达到 15 秒则记休息。
- 插件/前端快照里的 `fullscreen_active`、休息计时卡片和 `rest_plugin` 的即时判断仍现场查窗口，不读进程内 flag。

## 为什么这样

只在 settle 瞬间检查会漏掉“分钟内打开又关闭”的提醒，也会把“结算瞬间刚打开”放大成整分钟休息。按 2 秒现场查窗口累计秒数，既覆盖中途开关，又不保留跨分钟的布尔状态。

曾经用 `AtomicBool fullscreen_active` 在创建/关闭窗口时置位；窗口创建失败、销毁事件没跑到或窗口已销毁但 flag 仍为 true 时，settle 会连续数小时 `fscreen=true active=false`。现在的累计值每 2 秒重新从窗口存在性采样，并在 settle 清零，不会跨分钟残留。

## 不要做的

- 不要用创建/关闭事件维护跨分钟 `AtomicBool` 作为权威
- 不要在 `skip` / `snooze` 里靠清 flag「恢复追踪」——关窗后下一次 2 秒采样自然停止累计
- 不要把 activity snapshot 里的 `fullscreen_active` 理解成独立开关，它只是窗口存在性的 API 形状
