# 工程记忆实现对照

2026-12-17 的源码快照。下文区分可观察的实现、文档承诺和拟采用的做法。未对四套系统做同库质量对测。设计取舍见 [ADR-0002](../adr/0002-personal-engineering-memory.md)。

## 给后续 Agent 的复核方法

日常按[版本入口](../DEVELOPMENT-GUIDE.md)和本仓测试开发。只有需要核实外部实现、版本差异或宿主接入能力时，才需要参考项目。以下路径全部相对于表中对应的根目录。先检查本次任务已经提供的路径。仍缺少位置时，只向用户索取需要的那一个目录。例如可以问「为核对候选提炼的取消行为，请提供 respire-pi 的本地仓库根目录，里面应有 `lib/wrap-up.js`。」复核 omo 时请用户提供包含 `plugin/extensions` 的运行时根目录和版本，无需提供个人记忆库或凭据。

| 根目录代号 | 快照 | 识别文件 |
|---|---|---|
| M，Memocap 当前仓库 | `ad9b6a9d6ff27799fc6ec15a063916dafdfa0ecf` | `src/commands/observable.rs` |
| O，omo 运行时 | `5.1.135` | `plugin/extensions/omo-memory-commands.js` |
| A，Akasha | `0d38d6baf8576e6eb5d6a411ce9095f97a31f3b1` | `apps/server/src/modules/search/service.ts` |
| R，Respire 主仓库 | `a9953f837930430134b6fb5a5a3a4d17e66d5c60` | `apps/core/crates/memory-core/src/query/recall.rs` |
| P，respire-pi | `c0bdf3bec2aceb0232b0ca65342c46a90f267d16` | `lib/wrap-up.js` |
| G，respire-general | `8c99e78bb9184410cf519212c6c0225cdf01cfc6` | `README.md` |

对 Git 仓库可在对应根目录用 `git show <commit>:<相对路径>` 只读查看，按符号或字面量定位，不切换用户分支。若版本不可得，注明实际版本和差异，继续不依赖它的工作。文档和测试报告只写根目录代号、相对路径、版本及脱敏样例。以下符号是定位提示，升级后先核对调用方再移植。

## M · 哪些行为已有证据

| 入口 | 0.8 行为 | 下游影响 |
|---|---|---|
| `src/scope.rs` 的 `resolve`、`derive_scope`，`src/commands/targets.rs` | 普通路径可持久化仓库 ID。只读解析走独立路径。非 Git 目录也有自己的身份 | 10A 用只读解析定位。工作空间根目录不能代表其下所有仓库 |
| `README.md` 的 Recall、Receipts 和 Learn，`src/main.rs` | 默认全库查询。仓库上下文与精确 placement 分离。原插件提供候选预览及独立读回，回合末自动捕获已退役 | 保留完整性、精确范围和读回用例，重建宿主交互 |
| `scripts/evaluate-retrieval.mjs` 的 `query-mode`、`validateMemories`、`referenceBlock` | 原始查询路径也依赖插件。调参集上两种模式各通过 11/12，见 [A 步复现](../V09-IMPLEMENTATION.md) | A1 单测纯 CLI。调参结果不能证明新算法收益 |
| `docs/SCHEMA-VERSIONING.md` 的 Organization 与 Activity | 整理依赖快照校验，当前不会产生完整修订历史。activity 有保留窗口且可能漏记 | 10C 展示覆盖期，11B 单独保存修订 |

一次本地检查中，同仓主树、嵌套 linked worktree 的 Memocap 只读解析得到同一 ID，另一仓的主树与 detached 工作树也相同。另一项检查从两个独立会话找到了带随机值的共享文件。两次都提示了记录类型，且会话主动搜索了文件。后一项只证明文件搜索可行。自动召回需用 10A 的无文件样例另测。

## O · 长期记忆和当前工作

在 `plugin/extensions/omo-memory-commands.js` 搜索 `registerCommand("remember"`。处理器发送持久化请求，让助手选择文件、避免重复并确认位置。`registerCommand("memory"` 查看身份、仓库及 HEAD。`registerCommand("reflect"` 检查开关和当前会话的反思能力。`sleeptime` 路径读取步数、压缩触发和身份覆盖配置。运行时文件经过打包，符号比行号稳定。

`plugin/extensions/reflection-persona.md` 将持久事实、偏好和更正与多步骤可复用流程分开。10A 采用自然语言请求和显式结果，11C 借鉴反思触发。保存成功需有 Memocap 读回，不能用宿主已接收请求替代。当前没有证据证明不同身份必然共享记忆、Skill 能控制宿主的后台反思、或任一特定版本提供全部所需钩子。按[宿主探针](../design/CAPTURE-AND-STORAGE.md)验证。

## P、R、G · 限制自动提炼的范围

1. P 的 `lib/index.js` 在请求时以 `query`、`top_k` 查找标题。`lib/tools.js` 的 `registerMemoryTools` 区分查候选、读正文和写入。`README.md` 的 Use 说明前缀保存先进入待处理，再查重、检查目标、读回。G 的 `README.md` 将可移植部分限定为 Skill 和 MCP，自动触发需要宿主支持。
2. P 的 `lib/wrap-up.js` 中 `snapshot` 对齐最近用户请求，提取本次文字并拒绝过长或疑似含密钥的上下文。`bounded` 检查取消并与操作竞争。`wrapUp` 约束来源，要求用户陈述或成功工具观察的原句，保留否定。该版本上限为 30 秒、4 轮、8 次工具操作、一次尝试写入。限制是参考实现的参数。11C 先限制每事件一条候选，按实际成本决定是否增加后台模型调用。
3. R 的 `apps/runtime/crates/commands/src/runtime_http/v1/recall.rs` 接受可选项目和空间。`reads.rs` 处理活动空间，`apps/core/crates/memory-core/src/query/recall.rs` 对非空 `project` 做精确比较。Pi 自动调用没有带这项过滤。12A 需同时测试宿主传参和核心过滤。
4. R 的 `apps/runtime/crates/commands/src/runtime_http/v1/writes.rs` 和 `memory_intent.rs` 可复核事务与请求指纹。`apps/runtime/crates/storage/src/transport/local/feedback.rs` 有查询日志写入路径。11A 借鉴同请求去重，活动统计默认不保留原始查询。工具成功只说明操作执行成功，不能自动证明因果结论。

[早期评审](../RESPIRE-DESIGN-REVIEW.md)记录了当时可见的 CLI 和适配层。这次可直接核对主仓 Core 的项目过滤。语义检索优劣仍需要独立对照。

## A · 可验证的知识与排序

| 相对路径和符号 | 核对到的机制 | 应用和限制 |
|---|---|---|
| `examples/mcp/akasha-facts-protocol.md`、`apps/server/src/transport/mcp/factsTools.ts` | 客户端提交 Space 和 repos。`packages/shared/src/scope.ts` 规范化仓库名 | 10A 保留 Memocap 原有 ID。不能靠工作树目录名自动判定业务归属 |
| `apps/server/src/modules/facts/service.ts` 的 `upsertFact`、`supersedeOrInvalidateItem`、`mergeDuplicateFacts` | 关联范围、版本演进、冲突及替代是不同操作。`packages/shared/src/redact.ts` 对证据引用做本地检查 | 11B 保存证据和版本，重新核对来源后才更新验证时间。有效的引用格式不能证明事实仍成立 |
| `apps/server/src/modules/search/service.ts` 的 `getContext`、`computeTaskHintScore`、`getItemDetail` | 置顶和任务提示参与分层加载。传入环境时还允许 global | 12A 分开测试通用与环境限定记录。`packages/shared/src/schemas.ts` 的关键词检索没有同样的环境参数 |
| 同文件 `ranked`、`scored_final`、`searchKnowledgeDetailed`、`searchKnowledgeTracked` | 词项稀有度、符号和标题参与排序，融合全文及三元组排名，再使用可信状态调整权重。lookup 和 dedup 的跟踪标签不证明排序不同 | 用消融评测逐项检验。不要照搬 PostgreSQL 权重，或仅靠降权处理失效与禁止项 |
| `README.md` 的 Web Workbench、`getFullItemWithHistory` | 文档列出浏览、编辑、修订差异。服务端提供详细历史查询 | 10B 先做只读详情，11B 再增加版本对比。未在此调研中验证其前端交互 |
