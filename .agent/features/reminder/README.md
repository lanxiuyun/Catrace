# Block 切分与提醒

根据分钟活跃记录，按滑动窗口切分活跃/休息 block，满足条件时弹出提醒。活跃本身由系统 idle（Windows/macOS/Linux X11/GNOME Wayland）产生。

## 涉及文件

- `src-tauri/src/db.rs` — block 切分算法 `compute_completed_blocks` + 提醒判定 `check_should_notify`
- `src-tauri/src/rest_plugin.rs` — 内置久坐插件：`ReminderState`、结算入口、toast 通知与 timer 事件
- `src-tauri/src/lib.rs` — 分钟循环回调 `rest_plugin::on_minute_settled`；mode API 钳制
- `src/utils/timeBlocks.ts` — 前端 block 切分（概览视图使用）

## 核心算法

**block 切分**：从首个有记录时间点向后扫描，以 `window_minutes` 为窗口：
- 窗口内遇连续 `break_minutes` 休息 → 休息 block
- 窗口内无足够连续休息 → 活跃 block
- 切分仅考虑已发生分钟（索引 ≤ nowIdx），未来 null 不当作连续休息

**提醒判定**（`check_should_notify`）：
- 前一已完成 block 为活跃 → 提醒
- 前一已完成 block 为休息，当前进行中 block ≥ `window_minutes` → 提醒
- 其余不提醒

**休息即静音**：当前分钟在休息时，不分发通知且清除 snooze。

macOS 上活跃判定读系统 idle，不再依赖辅助功能权限。见 [[input-monitoring]]。

**自动间隔提醒**：通知触发后自动设置 `snooze_interval_minutes`（默认 3min）间隔；用户手动 5/10 分钟覆盖自动值。

## 提醒操作（进程级状态，重启后重置）

| 操作 | 效果 |
|------|------|
| 跳过本次 | 当前 block 完成前不再提醒 |
| 5分钟后提醒 | 推迟 5 分钟 |
| 10分钟后提醒 | 推迟 10 分钟 |
| 自动间隔提醒 | 触发后自动按 `snooze_interval_minutes` 间隔再弹 |

## 提醒场景速查（`window=45, break=5, snooze=3`）

> 提醒只在**当前分钟活跃**时检查。休息分钟不检查。

| 场景 | 结果 |
|---|---|
| 活跃 45min → 继续活跃 | 0:45 弹 → 每 3min 再弹 |
| 活跃 45min → 休息 1min → 活跃 | 休息时不催，复工后弹 |
| 活跃 45min → 休息 4min → 活跃 | 休息不够，复工即催 |
| 活跃 45min → 休息够 5min | 不提醒 |
| 活跃 45min → 休息 5min → 再活跃 45min | 1:35 弹 |
| 活跃 40min 进行中 | 不提醒 |
| 全天休息 | 不提醒 |


## UI 入口

- **功能插件 → 久坐**：[RestSettings.tsx](../../../src/app/pages/plugins/RestSettings.tsx)
  - 节奏：`window_minutes` / `break_minutes` / `snooze_interval_minutes`
  - 文案：`reminder_title` / `reminder_body`
  - 测试通知（内容区外按钮）
- **提醒方式**：Toast 或光标所在屏的全屏倒计时；全屏背景、透明度和填充方式在插件详情配置。
- 入口分工见[系统设置](../settings/README.md)。

## 子文档

- [久坐提醒的Toast与全屏显示契约.md](久坐提醒的Toast与全屏显示契约.md) — Toast / fullscreen 行为契约

## 配置

| 配置名 | 说明 | 默认值 |
|--------|------|--------|
| `window_minutes` | 工作窗口（分钟） | 45 |
| `break_minutes` | 连续休息断开阈值（分钟） | 5 |
| `snooze_interval_minutes` | 重复提醒间隔（分钟） | 3 |

## 测试

`db.rs` 的 `tests` 模块覆盖 block 切分与提醒判定，`rest_plugin.rs` 的 `tests` 模块覆盖提醒状态机；详见 [test-strategy.md](../../reference/test-strategy.md)。
