# Debug 页 Signal 分钟桶展示

## 目的

验证目标：运行 ≥2 分钟后 `signal_minutes` 有 dominant / foreground_sample_count。
接口为 `get_recent_signal_minutes` / `get_signal_runtime_config`。

## 实现

`src/app/pages/debug/SignalPanel.tsx` 的「Signal 分钟桶」面板，页面容器是 `src/app/pages/Debug.tsx`：

- 每 2s 与媒体调试一并刷新
- 面板标题右侧：pending 桶数
- 当前分钟前台采样次数移到上方「实时状态」面板
- 最近 12 条落库分钟：时间（分钟结束 ts）、主导应用、前台采样

## 手测

1. `pnpm tauri dev`，打开 Debug，运行 ≥2 分钟并动键鼠。
2. 表中出现行，前台采样次数随前台窗口采样增长。
