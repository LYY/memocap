# 从新会话开始开发 Memocap

本文是迭代入口。先读 [ADR-0002 已确认的八项决策](adr/0002-personal-engineering-memory.md)。版本划分和接口仍是实施建议，完成状态由已合入代码、测试和发布记录确认。

## 选择任务

每轮先选取[跨版本验收矩阵](ACCEPTANCE-MATRIX.md)中对应版本及以前的用例。新增文档是实施规格，实际结果由实现 PR 记录。

| 阶段 | 详细契约 |
|---|---|
| 0.9 | [文件处置和测试迁移](V09-CUT-MATRIX.md)、[隐私边界](design/PRIVACY.md) |
| 0.10 | [宿主接入](design/HOST-INTEGRATION.md)、[统计事件](design/ANALYTICS-EVENTS.md) |
| 0.11 | [记忆准入](design/MEMORY-ADMISSION.md)、[数据变更与恢复](design/DATA-INVARIANTS.md) |
| 0.12 | [召回与评测](design/RETRIEVAL-AND-EVALUATION.md)、[用例 R01 至 R06](ACCEPTANCE-MATRIX.md) |

### 任务入口

| 目标 | 从哪里开始 | 何时需要额外资料 |
|---|---|---|
| 更换宿主、迁移与跨项目复用 | [宿主独立性和适用范围](design/PORTABILITY-AND-SCOPE.md) | 实际导入时索取用户指定的来源目录，测试使用合成库 |
| 0.9 裁剪 | [裁剪决策](LOCAL-CORE-BASELINE.md) 和 [执行手册 A 至 F](V09-IMPLEMENTATION.md) | 切换前核对实际数据位置和远端使用情况 |
| 0.10 重新接入 | [10A 至 10C](ITERATION-BACKLOG.md) 和[逐版计划](releases/IMPLEMENTATION.md) | 宿主版本和实际可用的 Skill 入口 |
| 0.11 主动记忆 | [11A 至 11C](ITERATION-BACKLOG.md) 和[采集状态机](design/CAPTURE-AND-STORAGE.md) | 上一版真实 DDL、宿主事件可用性 |
| 0.12 召回 | [12B 后 12A](ITERATION-BACKLOG.md) 和[检索评测](design/RETRIEVAL-AND-EVALUATION.md) | 固定基线、新的脱敏失败样本和资源预算 |
| 排查记忆来源和展示 | [工作台](design/WORKBENCH.md) | 当前库的只读状态与脱敏回执 |
| 回看设计缘由 | [需求与路线](PERSONAL-MEMORY-ROADMAP.md)、[决策记录](adr/0002-personal-engineering-memory.md)、[参考实现](research/ENGINEERING-MEMORY.md) | 仅在外部行为需要重新核实时，按参考实现开头的说明向用户询问缺少的本地目录 |

## 开工和交接

1. 读取仓库 `AGENTS.md` 和对应任务。核对当前版本、分支和未提交改动。检查任务涉及的命令、测试与数据结构是否已经实现。若与设计不同，先记录具体差异及其对验收的影响。
2. 以任务编号找到[合成测试场景](ITERATION-BACKLOG.md)。先用上一版本证明当前行为，再实现目标行为。用户真实数据库只用于经授权的验证，自动测试使用隔离库。涉及存储时阅读 [ADR-0001](adr/0001-single-database-compatible-evolution.md) 和 [schema 契约](SCHEMA-VERSIONING.md)。
3. 把结果写回对应任务或实现 PR。记录编号、基线提交、变动接口、验证方法和结果、数据迁移状态、未解决的问题及下一项依赖。版本发布时更新双语说明和实际支持矩阵。

新会话示例指令如下。

> 按 docs/DEVELOPMENT-GUIDE.md 开始 11A。核对 10A 和 10B 已实现的入口，先验证候选重复提交、并发审核和响应丢失，再完成候选审阅流程。记录当前版本的验收结果和剩余限制。
