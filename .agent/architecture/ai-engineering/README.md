# Catrace AI 工程体系

目标：让 AI 在 Catrace 中默认按可验证的工程流程工作，并把每次纠错沉淀成下一次自动生效的约束，而不是不断堆叠提示词。

## 分层

| 层 | 作用 | 入口 |
|---|---|---|
| 默认入口 | 所有任务都适用的判断规则、权限边界与交付要求 | [AGENTS.md](../../../AGENTS.md) |
| 任务 Skills | 按任务类型展开步骤：修 Bug、做功能、固化约束 | [bug-fix](../../skills/bug-fix/README.md) · [feature-development](../../skills/feature-development/README.md) · [constraint-hardening](../../skills/constraint-hardening/README.md) |
| 项目知识 | 功能行为、架构边界、用户视角功能地图、已有硬约束 | [feature-map](feature-map.md) · [constraint-ledger](constraint-ledger.md) · `.agent/features/` |
| 验证闭环 | 把判断变成可重复执行的检查 | [test-strategy](../../reference/test-strategy.md) · `pnpm verify` · CI · `cargo test` |
| 自我改进循环 | 发现重复错误后，优先修改约束与验证工具，而不是只补文档 | [constraint-hardening](../../skills/constraint-hardening/README.md) |

简单任务可以合并流程步骤，但不能跳过验收与验证。硬约束优先落在架构、API、类型、静态检查、测试和 CI；文字只保留需要工程判断、产品取舍或权限边界的内容。

## 默认闭环

1. **理解**：先读相关源码、测试与 `.agent` 文档；用自己的话确认目标、边界和歧义。
2. **定义验收**：Bug 先有可失败的复现测试；功能先写清可观察行为、边界和反例。
3. **实现**：先考虑能否通过 API/类型/架构让错误写法不可行或难写；保持最小改动。
4. **验证**：运行与改动相关的确定性检查；编译通过不等于功能完成。
5. **交付**：说明改动、实际验证证据、未验证场景与剩余风险。
6. **沉淀**：把值得长期保留的教训变成测试、静态契约、架构边界或最小文档规则。

## 纠错下沉顺序

每次用户纠错或发现重复问题时，按以下顺序判断，能往上走就不要只往下写文字：

1. **架构/API**：能否通过唯一入口、所有权、状态模型让错误无法表达？例如用 `getMinute()` / `getNow()` 区分时间语义，而不是让调用者猜 `get()`。
2. **类型与静态检查**：能否让编译器、类型系统或源码契约测试直接拒绝错误写法？
3. **回归测试**：能否用纯逻辑、组件或 Rust 模块测试固定行为？优先补在最低成本、最接近根因的层。
4. **运行时/实机验证**：mock 无法证明的窗口焦点、DPI、多屏、系统通知等，按 `test-strategy` 在授权范围内验证。
5. **最小文档规则**：只有不可机械化的判断才写进 skill、feature 文档或 `AGENTS.md`，并说明为什么不能自动化。

新增或收紧硬约束后，在 [constraint-ledger](constraint-ledger.md) 登记载体与验证方式；如果某个旧文档规则已经被测试或静态检查覆盖，应删减或改写为指向该检查的说明，避免同一规则在 prose 中重复漂移。

## 多 Agent 协作

- 主 Agent 先按**文件范围或职责**拆分任务，明确每个 Agent 的写入边界；不要让多个 Agent 同时改同一文件。
- 子 Agent 只做分配范围内的工作，不启动 dev server，不提交，不修改范围外文件；完成后汇报改动文件、实际运行的验证和未验证风险。
- 前后端、Rust 与文档可以并行，但共享契约（命令名、事件字段、配置键）必须约定由一方拥有并通知集成者。
- 集成者负责检查完整 diff、处理冲突与重复逻辑，并运行全量或跨模块验证；未验证的改动不得当作完成交付。
- 遵守 `AGENTS.md` 的权限、提交与 Playwright 规则：需要用户授权的实机验证或提交动作不能被并行流程绕过。

## 相关文档

- [测试策略](../../reference/test-strategy.md)
- [功能地图](feature-map.md)
- [硬约束台账](constraint-ledger.md)
- [Bug 修复流程](../../skills/bug-fix/README.md)
- [功能开发流程](../../skills/feature-development/README.md)
- [约束固化流程](../../skills/constraint-hardening/README.md)
- [项目规则入口](../../../AGENTS.md)
