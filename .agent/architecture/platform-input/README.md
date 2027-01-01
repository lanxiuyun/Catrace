# 平台输入层

跨平台系统 idle 的模块组织。

## 模块层级

```text
lib.rs (run 入口)
└── signal::start_activity_sampling
    ├── Windows GetLastInputInfo / macOS CGEventSourceSecondsSinceLastEventType
    │   └── 2s 采样 → ActivityState.active_seconds += 2
    ├── Linux X11: XScreenSaverQueryInfo
    ├── Linux GNOME Wayland: org.gnome.Mutter.IdleMonitor.GetIdletime
    └── 前台采样 → Signal 分钟桶
```

## 数据流

```text
系统 idle → ActivityState.active_seconds（2s 命中 +2 秒，分钟 >=15 秒活跃）
前台采样 → Signal dominant process
          ↓
每分钟 settle → active_seconds + 媒体/屏幕/插件来源 → SQLite / 提醒
```

## 关键约定

- 活跃判定不再常驻轮询键鼠；Windows/macOS/Linux 只读系统 idle。
- `ActivityState.active_seconds` 是分钟累计活跃秒数，结算时读取并清零。
- 2 秒采样命中一次记 2 秒，因此阈值 `>=15` 实际需要 8 次命中（16 秒）。
- 无 X11/GNOME idle 的 Linux 桌面暂不产生活跃数据，也不再写伪造的休息分钟。
- **禁止**对常驻路径使用 `DeviceEvents`（Windows 100µs busy-poll）。
- 采样线程在 signal 模块 `thread::spawn`，生命周期跟随进程。

## 新增系统输入源时的修改点

1. 在 `activity.rs` 增加来源常量与融合规则。
2. 在 `signal.rs` 写采样线程，只产出 `ActivityState` 或来源事实。
3. 在 `lib.rs` settle 写 `activity_sources`，再融合成 `records.is_active`。
4. 平台代码必须 `#[cfg]` 隔离；不可用时明确关闭采样，不用键鼠猜测。
