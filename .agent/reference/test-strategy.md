# 测试策略

## 默认完整门禁

交付前运行 `pnpm verify`，按顺序执行 CI 对应的四项检查：`pnpm typecheck`、`pnpm test`、`pnpm build`、`cargo test --locked --manifest-path src-tauri/Cargo.toml --lib`。具体模块与测试数量以源码为准，不在文档缓存计数。

局部修改可按变更范围先跑定向测试，但交付必须给出实际执行的命令与结果；编译或构建通过不能代替功能完成。

- [test-react-state.mjs](../../scripts/test-react-state.mjs)：zustand registry／Event Hub、语言与主题跨窗事件、bootstrap 身份分流。
- [scripts/](../../scripts/) 的 test-*.mjs：插件模块、安装来源、源码契约等 source-backed 回归。
- [toast.test.mjs](../../src/app/windows/toast/toast.test.mjs)：Toast 纯逻辑、计时、Bus 和卸载资源回收。
- Rust 重点覆盖 block／提醒、Bus、插件安装安全与来源、平台通知和窗口纯逻辑。真实网络 smoke 与桌面焦点不能仅靠 mock 证明。

## 验证分层

- **L1 静态／类型／单测**：`pnpm typecheck`、`pnpm test`、Rust lib 单测；默认自动执行，无桌面副作用。
- **L2 无头集成／内存 DB**：mock Tauri、SQLite 内存库与纯逻辑集成；使用临时目录或内存状态，不写用户 AppData、不联网、不操作桌面。
- **L3 隔离应用／授权 Playwright**：仅用户明确授权时运行，可连接已运行的 Tauri 窗口或隔离构建；不得自动启动 dev／preview。
- **L4 真实桌面／原生权限**：Win32 焦点、DPI、层级、多屏、系统通知等实机验证；仅用户明确授权时执行，不以浏览器替身证明，不触碰真实用户数据或配置。

## 验证顺序

先跑与改动最相关的定向测试，再按 L1 → L2 → L3 → L4 逐步扩大范围。失败时先写出可重复的复现或失败测试，再修复并重新验证。

## UI 与原生窗口

只有用户明确要求时才运行 L3/L4，不自动启动 dev／preview，不以浏览器替身证明 Win32 焦点、DPI 或原生层级正确。临时探索测试放 `e2e-temp/`。UI 用 DOM／截图断言；多屏、缩放、首次点击、轻量模式重建与停止后台进程需各自的实机证据。纯模块测试使用 mock Tauri，不写用户 AppData、不联网、不操作桌面。

## 交付证据

交付时列出实际执行的命令与结果、通过／失败／跳过项、未验证范围及剩余风险；未授权或无法运行的验证必须明确写出，不能假设通过，也不得以编译通过代替功能完成。
