# Signal 采集、表结构与隐私

## 采集线程

| 线程 | 频率 | 写入 |
|------|------|------|
| Foreground | 1Hz | 分钟桶进程名频次（锁外 `get_active_window`） |
| System idle | 2s | Windows/macOS/Linux X11/GNOME；命中一次 → `ActivityState.active_seconds += 2`；分钟 `>=15` 秒算活跃 |

Windows 用 `GetLastInputInfo`，macOS 用 `CGEventSourceSecondsSinceLastEventType`，Linux 用 X11 / GNOME Wayland idle；都不需要读取按键内容。macOS 活跃判定也不再依赖辅助功能。见 [[input-monitoring]]。

## 分钟时间约定

- 桶键：`floor(unix/60)*60`（窗口 **开始**）
- 落库 `signal_minutes.timestamp` = 桶键 **+ 60**，与 `records.timestamp`（settle 整分）对齐
- settle：`persist_drained` 在写 `insert_record` 前 drain，dominant 回填 `process_name`

## 表 `signal_minutes`

```
timestamp PK
dominant_process_name
foreground_sample_count / foreground_counts_json
key_count / key_sequence_json / key_sequence_enabled
mouse_distance_px / mouse_sample_count / mouse_seconds_json
collector_version
```

- 独立表，不污染 `records` 提醒查询
- signal 写失败只 log，不挡活跃记录与提醒
- `key_*` / `mouse_*` 列保留兼容旧库；当前不再写入，也没有对应 UI

## 表 `activity_sources`

```
timestamp INTEGER
source TEXT
active INTEGER
observed_at INTEGER
PRIMARY KEY (timestamp, source)
```

- 分钟 × 来源的捕获事实；有行 = 该来源这一分钟有数据，没有行 = 没捕获到。
- `active=1` 是正向活跃证据，`active=0` 是捕获到了但没有正向证据。
- 内置来源：`input`、`media`、`screen`；全屏休息写 `host.fullscreen` gate；插件写 `plugin.<插件 id>.<来源>`。
- `records.is_active` 由来源表融合；插件不能直接写这个最终结果。
- 迟到来源只重算历史 `records.is_active`，不重放提醒。原始摄像头帧、压力值、按键内容都不进这张表。

## 鼠标

- 当前不再采集鼠标坐标或位移；`signal_minutes.mouse_*` 只保留历史字段。
- 不存坐标、不存轨迹点。

## 与旧 input-monitoring 关系

- 原 `lib.rs` 内嵌采样已下沉 `signal.rs`
- 活跃判定使用 2 秒 idle 采样累计的 `active_seconds`，分钟达到 15 秒即活跃；久坐策略仍由 rest 插件消费最终分钟结果
- 当前 `signal_minutes` 只记录前台进程与采样次数；不要塞进 `records` JSON 大杂烩

相关：[[database]] · [[input-monitoring]]
