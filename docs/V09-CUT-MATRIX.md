# 0.9 文件处置矩阵

范围为 `git ls-tree -r --name-only ad9b6a9d6ff27799fc6ec15a063916dafdfa0ecf` 的 458 个路径。每个路径列一次。分组是实施建议，按路径与依赖线索分类。实际删除前按[执行手册](V09-IMPLEMENTATION.md)复核调用关系，记录保留断言迁到的测试名。遇到新增文件按真实消费者归类。

## 混合文件的拆分依据

| 旧入口 | 接收行为的测试 | 退出前检查 |
|---|---|---|
| `plugin-query`、`plugin-reference-budget` | `tests/cjk_recall.rs`、`tests/recall_complete_budget.rs`、A1 | 保留完整正文与截断语义，旧宿主渲染单列 |
| `plugin-readback`、`plugin-identity-native` | `tests/exact_read.rs`、`tests/repository_identity.rs` | ID 与归属共同核对，错仓读回失败 |
| `maintenance-*`、`plugin-organization-*` | `tests/organization.rs`、`tests/maintenance_native*.rs` | 事务失败、过期快照和组内原子性 |
| `setup-*`、`release-*` | `tests/schema_compatibility.rs`、原生资产检查 | 旧库保护、发布来源、异常中止 |
| `tests/repository_identity/targets.rs` | 同文件的公开参数测试及 Rust 核心测试 | 撤下隐藏参数后仍验证 ID-only 和冻结目标 |

在每个实现 PR 对照 `git diff --name-status` 检查变更。尚未找到等价断言时先补测试。禁止按目录执行批量清理。

## A1 替换后退出（1）

先跑旧版两种模式，A1 比较器通过后在 C 移除旧 runner。

- `scripts/evaluate-retrieval.mjs`

## A1 迁移协议测试（1）

将预算覆盖、参数冲突和错误协议输入迁入 CLI runner 测试，旧宿主加载断言随 C 退出。

- `tests/retrieval-evaluation/protocol-option.test.mjs`

## B 隐私边界（3）

用模拟凭据和普通业务编号分别测试，拦截明显凭据，保留正常查询词和 2.3 历史解码。

- `src/activity/model.rs`
- `src/activity/validation.rs`
- `src/operation/recall.rs`

## B 至 D 拆分复核（52）

保留本地分支和相应断言。B 合并普通命令，C 移除宿主隐藏输入，D 清理远端分派。Git remote、历史来源枚举和 --caller-json 保留。纯本地文件无需改写。

- `src/cli.rs`
- `src/cli/domains.rs`
- `src/cli/targets.rs`
- `src/cli/transfers.rs`
- `src/commands.rs`
- `src/commands/domain.rs`
- `src/commands/observable.rs`
- `src/commands/observable/render.rs`
- `src/commands/observable/scope.rs`
- `src/commands/organization.rs`
- `src/commands/recall.rs`
- `src/commands/scope.rs`
- `src/commands/targets.rs`
- `src/config.rs`
- `src/lib.rs`
- `src/main.rs`
- `src/operation.rs`
- `src/operation/caller.rs`
- `src/operation/execution.rs`
- `src/operation/history.rs`
- `src/operation/reads.rs`
- `src/operation/writes.rs`
- `src/repository.rs`
- `src/scope.rs`
- `src/scope/descriptor.rs`
- `src/scope/readonly.rs`
- `src/store/schema/testing.rs`
- `tests/activity_maintenance.rs`
- `tests/activity_store.rs`
- `tests/caller_provenance.rs`
- `tests/capture_review.rs`
- `tests/cjk_recall.rs`
- `tests/cli.rs`
- `tests/copy_move_cli.rs`
- `tests/domain_cli.rs`
- `tests/explicit_targets.rs`
- `tests/maintenance_native/support.rs`
- `tests/maintenance_native_boundaries.rs`
- `tests/organization/boundaries.rs`
- `tests/organization/support.rs`
- `tests/repository_identity.rs`
- `tests/repository_identity/targets.rs`
- `tests/schema_compatibility.rs`
- `tests/schema_compatibility/malformed.rs`
- `tests/schema_compatibility/preservation.rs`
- `tests/schema_docs_contract.rs`
- `tests/scope.rs`
- `tests/scope/readonly.rs`
- `tests/scope_docs_contract.rs`
- `tests/support/observable.rs`
- `tests/support/receipt_cli.rs`
- `tests/visible_stack_cli.rs`

## C 改写发布契约（22）

保留原生构建、来源、校验和、冲突及失败测试。先改 CI 消费者，再移除 npm registry 专用任务、夹具和测试。Cargo 更新锁文件。

- `.github/workflows/ci.yml`
- `.github/workflows/release.yml`
- `AGENTS.md`
- `Cargo.lock`
- `Cargo.toml`
- `README-CN.md`
- `README.md`
- `scripts/check-release.mjs`
- `scripts/test-node-contracts.mjs`
- `tests/ci-node-tests.test.cjs`
- `tests/ci_package_contract.rs`
- `tests/release-ancestry.test.cjs`
- `tests/release-check.test.cjs`
- `tests/release-reconciliation.test.cjs`
- `tests/release-registry-retry.test.cjs`
- `tests/release-registry.test.cjs`
- `tests/release_identity.rs`
- `tests/release_workflow.rs`
- `tests/release_workflow_mutations.rs`
- `tests/support/release_assets_workflow.rs`
- `tests/support/release_registry_workflow.rs`
- `tests/support/release_workflow.rs`

## C 更新现行文档（5）

安装、发布、升级改为原生 CLI。远端部署到 D 时标历史。检查编译期引用和文档测试。

- `docs/DEPLOYMENT.md`
- `docs/INSTALL-AGENT.md`
- `docs/INSTALL.md`
- `docs/RELEASE-TRUST.md`
- `docs/SCHEMA-VERSIONING.md`

## C 迁移行为测试（84）

将范围、身份、读回、预算和整理断言移入本地集成测试。确认式学习及触发样例转为 10A 和 11C 验收。纯宿主驱动退出。

- `tests/capture-published-upgrade-release.test.cjs`
- `tests/capture-published-upgrade.integration.test.cjs`
- `tests/capture-published-upgrade.test.cjs`
- `tests/capture-published-upgrade/host.cjs`
- `tests/capture-published-upgrade/package.cjs`
- `tests/maintenance-continuity.test.cjs`
- `tests/maintenance-contract.test.cjs`
- `tests/maintenance-execution-profile.test.cjs`
- `tests/maintenance-executor.test.cjs`
- `tests/maintenance-fixture.cjs`
- `tests/maintenance-frames.test.cjs`
- `tests/maintenance-host-adversarial.integration.test.cjs`
- `tests/maintenance-host-evidence.integration.test.cjs`
- `tests/maintenance-host-lifecycle.integration.test.cjs`
- `tests/maintenance-host.integration.test.cjs`
- `tests/maintenance-input.test.cjs`
- `tests/maintenance-integration/fixture.cjs`
- `tests/maintenance-integration/host.cjs`
- `tests/maintenance-integration/mutations.cjs`
- `tests/maintenance-integration/native-probe.cjs`
- `tests/maintenance-integration/observer.mjs`
- `tests/maintenance-integration/scenarios.cjs`
- `tests/maintenance-native-probe.test.cjs`
- `tests/maintenance-observation-driver.cjs`
- `tests/maintenance-observation.test.cjs`
- `tests/maintenance-permission.test.cjs`
- `tests/maintenance-review.test.cjs`
- `tests/maintenance-runtime-adversarial.test.cjs`
- `tests/maintenance-runtime.test.cjs`
- `tests/maintenance-usage.test.cjs`
- `tests/opencode-applicability.integration.test.cjs`
- `tests/opencode-applicability/fixtures.cjs`
- `tests/opencode-applicability/observer.mjs`
- `tests/opencode-applicability/scenarios.cjs`
- `tests/opencode-capture-spike/control.cjs`
- `tests/opencode-capture-spike/observation.test.cjs`
- `tests/opencode-capture-spike/observer.mjs`
- `tests/opencode-capture/harness.cjs`
- `tests/opencode-v1-fixture.test.cjs`
- `tests/opencode-v1-organization.integration.test.cjs`
- `tests/opencode-v1.integration.test.cjs`
- `tests/opencode-v1/discovery.cjs`
- `tests/opencode-v1/host.cjs`
- `tests/opencode-v1/initialization-fixture.cjs`
- `tests/opencode-v1/initialization-host.cjs`
- `tests/opencode-v1/offline.cjs`
- `tests/opencode-v1/paths.cjs`
- `tests/opencode-v1/phases.cjs`
- `tests/plugin-access-fixture.cjs`
- `tests/plugin-authorization.test.cjs`
- `tests/plugin-bridge-fixtures.cjs`
- `tests/plugin-bridge-json-delimiter.test.cjs`
- `tests/plugin-bridge-process.test.cjs`
- `tests/plugin-bridge.test.cjs`
- `tests/plugin-commands.test.cjs`
- `tests/plugin-default-profile-driver.cjs`
- `tests/plugin-default-profile.test.cjs`
- `tests/plugin-fixture.cjs`
- `tests/plugin-hook-composition.test.cjs`
- `tests/plugin-identity-native.test.cjs`
- `tests/plugin-identity.test.cjs`
- `tests/plugin-integrity.test.cjs`
- `tests/plugin-learn.test.cjs`
- `tests/plugin-native-driver.cjs`
- `tests/plugin-organization-apply.test.cjs`
- `tests/plugin-organization-boundary.test.cjs`
- `tests/plugin-organization-host-output.test.cjs`
- `tests/plugin-organization-native.test.cjs`
- `tests/plugin-organization.test.cjs`
- `tests/plugin-policy.test.cjs`
- `tests/plugin-probe/production.cjs`
- `tests/plugin-protocol.test.cjs`
- `tests/plugin-query.test.cjs`
- `tests/plugin-readback.test.cjs`
- `tests/plugin-recall.test.cjs`
- `tests/plugin-reference-budget.test.cjs`
- `tests/policy-metadata-injection.test.cjs`
- `tests/setup-policy.test.cjs`
- `tests/setup-single-database.test.cjs`
- `tests/shared-policy.test.cjs`
- `tests/windows-policy-metadata.test.cjs`
- `tests/windows-policy-native.test.cjs`
- `tests/windows-policy-profile-native.test.cjs`
- `tests/windows-policy-profile.test.cjs`

## C 退出旧宿主测试（50）

原生安装和路径抢占以发行烟测替代。卸载、配置注入、插件事件与安装器生命周期用例随消费者退出。混合测试先移植仍有效的断言。

- `tests/host-cleanup-evidence.test.cjs`
- `tests/host-directory-identity.test.cjs`
- `tests/host-initialization.test.cjs`
- `tests/host-provider.test.cjs`
- `tests/host-request-budget.test.cjs`
- `tests/launcher-concurrency.test.cjs`
- `tests/launcher.test.cjs`
- `tests/packaged-cache.test.cjs`
- `tests/packaged-harness.test.cjs`
- `tests/packaged-link-location.cjs`
- `tests/packaged-link-location.test.cjs`
- `tests/packaged-runtime-path.test.cjs`
- `tests/packaged-runtime.cjs`
- `tests/plugin.test.cjs`
- `tests/setup-backend.test.cjs`
- `tests/setup-boundaries.test.cjs`
- `tests/setup-current-fixture.cjs`
- `tests/setup-current-upgrade.test.cjs`
- `tests/setup-fixture-native.test.cjs`
- `tests/setup-fixtures.cjs`
- `tests/setup-host-doctor.test.cjs`
- `tests/setup-host.test.cjs`
- `tests/setup-inventory-stdio.test.cjs`
- `tests/setup-isolated.test.cjs`
- `tests/setup-legacy-producer.test.cjs`
- `tests/setup-managed-config.test.cjs`
- `tests/setup-managed-discovery.test.cjs`
- `tests/setup-managed-owners.test.cjs`
- `tests/setup-managed-recovery.test.cjs`
- `tests/setup-managed.test.cjs`
- `tests/setup-manifest.test.cjs`
- `tests/setup-metadata-fixture.test.cjs`
- `tests/setup-metadata-routing.test.cjs`
- `tests/setup-package-bootstrap.test.cjs`
- `tests/setup-package-lifecycle-fixture.cjs`
- `tests/setup-package-lifecycle.cjs`
- `tests/setup-permission-fixtures.cjs`
- `tests/setup-permissions-lifecycle.test.cjs`
- `tests/setup-permissions.test.cjs`
- `tests/setup-plan.test.cjs`
- `tests/setup-process-exit.test.cjs`
- `tests/setup-process.test.cjs`
- `tests/setup-recovery.test.cjs`
- `tests/setup-update.test.cjs`
- `tests/setup-upgrade-contract.test.cjs`
- `tests/setup-v050-upgrade.integration.test.cjs`
- `tests/setup-v050-upgrade/prior.cjs`
- `tests/setup-v050-upgrade/scenario.cjs`
- `tests/setup-v050-upgrade/snapshots.cjs`
- `tests/setup.test.cjs`

## C 退出旧安装与宿主（85）

先取消 include_str!、npm 导出和安装器调用。在 A1 完成后移除旧文件。新 Skill 在 10A 重建。

- `bin/cache-lock.cjs`
- `bin/cli.cjs`
- `lib/opencode-host.js`
- `lib/policy.mjs`
- `lib/windows-policy-metadata.mjs`
- `package-lock.json`
- `package.json`
- `plugin/activity.js`
- `plugin/bridge.js`
- `plugin/capture/contract.js`
- `plugin/capture/execution-profile.js`
- `plugin/capture/observed/value.js`
- `plugin/capture/review-clock.js`
- `plugin/capture/screen.js`
- `plugin/capture/sources/read.js`
- `plugin/capture/sources/value.js`
- `plugin/cli.js`
- `plugin/commands.js`
- `plugin/discovery.js`
- `plugin/hooks.js`
- `plugin/index.js`
- `plugin/learn-evidence.js`
- `plugin/learn.js`
- `plugin/maintenance/assessment.js`
- `plugin/maintenance/backend.js`
- `plugin/maintenance/boundary.js`
- `plugin/maintenance/continuity.js`
- `plugin/maintenance/contract.js`
- `plugin/maintenance/executor.js`
- `plugin/maintenance/host-permission.js`
- `plugin/maintenance/input.js`
- `plugin/maintenance/observation.js`
- `plugin/maintenance/permission-target.js`
- `plugin/maintenance/permission.js`
- `plugin/maintenance/quote.js`
- `plugin/maintenance/registry.js`
- `plugin/maintenance/request.js`
- `plugin/maintenance/reviewer.js`
- `plugin/maintenance/runtime.js`
- `plugin/maintenance/scheduler.js`
- `plugin/maintenance/tasks.js`
- `plugin/maintenance/tool.js`
- `plugin/maintenance/usage.js`
- `plugin/memory-help.js`
- `plugin/operations.js`
- `plugin/organization-backend.js`
- `plugin/organization-contract.js`
- `plugin/organization.js`
- `plugin/permission-wildcard.js`
- `plugin/policy.js`
- `plugin/protocol.js`
- `plugin/query.js`
- `plugin/read-permission.js`
- `plugin/recall.js`
- `plugin/references.js`
- `plugin/targets.js`
- `plugin/tools.js`
- `scripts/install.ps1`
- `scripts/install.sh`
- `scripts/setup.mjs`
- `scripts/setup/arguments.mjs`
- `scripts/setup/backend.mjs`
- `scripts/setup/backups.mjs`
- `scripts/setup/cache.mjs`
- `scripts/setup/config.mjs`
- `scripts/setup/core.mjs`
- `scripts/setup/files.mjs`
- `scripts/setup/host.mjs`
- `scripts/setup/lifecycle.mjs`
- `scripts/setup/manifest.mjs`
- `scripts/setup/packages.mjs`
- `scripts/setup/permissions.mjs`
- `scripts/setup/plan.mjs`
- `scripts/setup/pnpm.mjs`
- `scripts/setup/policy.mjs`
- `scripts/setup/process.mjs`
- `scripts/setup/skill-discovery.mjs`
- `scripts/setup/skill-owner.mjs`
- `scripts/setup/skills.mjs`
- `scripts/setup/update.mjs`
- `skills/memocap/SKILL.md`
- `skills/memocap/references/memory-organization.md`
- `skills/memocap/references/memory-policy.md`
- `src/hosts.rs`
- `tests/hosts.rs`

## D 移除菜单（6）

先由 CLI 覆盖状态、归属、翻页和只读行为，再移除菜单与专用依赖。

- `src/tui.rs`
- `src/tui/paging.rs`
- `src/tui/paging_tests.rs`
- `src/tui/remote_test_support.rs`
- `src/tui/remote_tests.rs`
- `src/tui/tests.rs`

## D 远端退出（30）

按 D-remote 核对数据后退出。先拆分父测试模块与服务端夹具，保留本地幂等、恢复所需历史字段和拒绝旧配置测试。

- `.dockerignore`
- `Dockerfile`
- `compose.yaml`
- `src/commands/remote.rs`
- `src/operation/recovery.rs`
- `src/remote.rs`
- `src/remote/client.rs`
- `src/remote/domains.rs`
- `src/remote/receipts.rs`
- `src/remote/recovery.rs`
- `src/server.rs`
- `src/server/committed.rs`
- `src/server/context.rs`
- `src/server/recall.rs`
- `src/server/request.rs`
- `src/server/request/domains.rs`
- `src/server/request/transfers.rs`
- `src/server/routes.rs`
- `tests/exact_read/remote.rs`
- `tests/explicit_targets/remote.rs`
- `tests/library_recall_remote.rs`
- `tests/remote.rs`
- `tests/remote_receipts.rs`
- `tests/remote_v1_client.rs`
- `tests/remote_v1_lifecycle.rs`
- `tests/remote_v1_recovery.rs`
- `tests/remote_v1_recovery/transfer_conflict.rs`
- `tests/remote_v1_recovery/transfer_race.rs`
- `tests/repository_identity/remote.rs`
- `tests/support/receipt_server.rs`

## 保留本地能力（76）

保留行为和测试。仅按编译、数据契约或功能变更调整引用。

- `.gitattributes`
- `.gitignore`
- `CHANGELOG.md`
- `src/activity.rs`
- `src/activity/capture.rs`
- `src/activity/error.rs`
- `src/activity/references.rs`
- `src/activity/schema.rs`
- `src/activity/serde_ids.rs`
- `src/activity/testing/lifecycle.rs`
- `src/activity/testing/retention.rs`
- `src/discovery.rs`
- `src/inspection.rs`
- `src/inventory.rs`
- `src/organization.rs`
- `src/organization/apply.rs`
- `src/organization/database.rs`
- `src/organization/error.rs`
- `src/organization/ids.rs`
- `src/organization/maintenance.rs`
- `src/organization/model.rs`
- `src/organization/reads.rs`
- `src/organization/request.rs`
- `src/paths.rs`
- `src/readonly.rs`
- `src/receipt.rs`
- `src/receipt/context.rs`
- `src/receipt/ids.rs`
- `src/store.rs`
- `src/store/domains.rs`
- `src/store/inspection.rs`
- `src/store/schema.rs`
- `src/store/schema/baseline.rs`
- `src/store/schema/identity.rs`
- `src/store/schema/lex.rs`
- `src/store/schema/prior.rs`
- `src/store/schema/structure.rs`
- `src/store/schema/upgrade.rs`
- `src/store/schema/validation.rs`
- `src/store/transfers.rs`
- `src/store/transfers/operations.rs`
- `src/store/visible.rs`
- `src/store/visible/discovery.rs`
- `src/store/visible/lexical.rs`
- `src/store/visible/query.rs`
- `src/store/visible/recall.rs`
- `src/store/visible/shadow.rs`
- `tests/activity_cli.rs`
- `tests/activity_reference_contract.rs`
- `tests/capture_review/validation.rs`
- `tests/copy_move_store.rs`
- `tests/copy_move_store/validation_matrix.rs`
- `tests/domain_attachments.rs`
- `tests/domain_registry.rs`
- `tests/exact_read.rs`
- `tests/explicit_targets/query.rs`
- `tests/fixtures/schema-2.0.sql`
- `tests/fixtures/schema-2.2.sql`
- `tests/inventory_cli.rs`
- `tests/json_receipts.rs`
- `tests/library_recall.rs`
- `tests/maintenance_native.rs`
- `tests/maintenance_native_failures.rs`
- `tests/operation_id.rs`
- `tests/organization.rs`
- `tests/organization/apply.rs`
- `tests/organization/ignored.rs`
- `tests/organization/lifecycle.rs`
- `tests/organization/ordinary.rs`
- `tests/organization/requests.rs`
- `tests/organization/scans.rs`
- `tests/readonly_inspection.rs`
- `tests/recall_complete_budget.rs`
- `tests/repository_identity/transfers.rs`
- `tests/store.rs`
- `tests/visible_stack_store.rs`

## 保留评测（21）

保持冻结语料、历史结果和评分器可追溯。

- `tests/retrieval-evaluation/ACCEPTANCE.md`
- `tests/retrieval-evaluation/capture.json`
- `tests/retrieval-evaluation/cjk-before-tuning.json`
- `tests/retrieval-evaluation/cjk-bigram-tuning.json`
- `tests/retrieval-evaluation/cjk-corrected-lexical-tuning.json`
- `tests/retrieval-evaluation/cjk-trigram-tuning.json`
- `tests/retrieval-evaluation/corpus.json`
- `tests/retrieval-evaluation/current-0.5.0-holdout.json`
- `tests/retrieval-evaluation/current-0.5.0-tuning.json`
- `tests/retrieval-evaluation/freeze.json`
- `tests/retrieval-evaluation/holdout.expected.json`
- `tests/retrieval-evaluation/holdout.queries.json`
- `tests/retrieval-evaluation/scoring.mjs`
- `tests/retrieval-evaluation/scoring.test.mjs`
- `tests/retrieval-evaluation/semantic-paired-20261111-r1-decision.json`
- `tests/retrieval-evaluation/semantic-paired-20261111-r1-declaration.json`
- `tests/retrieval-evaluation/semantic-paired-20261111-r1-freeze.json`
- `tests/retrieval-evaluation/semantic-paired-20261111-r1-holdout.json`
- `tests/retrieval-evaluation/semantic-paired-20261111-r1-tuning.json`
- `tests/retrieval-evaluation/tuning.expected.json`
- `tests/retrieval-evaluation/tuning.queries.json`

## 归档证据（22）

保留历史结论与夹具，过时命令和链接注明对应版本，不作为现行安装说明。

- `docs/CAPTURE-AND-MAINTENANCE.md`
- `docs/LEXICAL-RECALL-EVALUATION.md`
- `docs/MEMORY-RECALL-IMPLEMENTATION.md`
- `docs/MEMORY-RECALL-IMPROVEMENT-PLAN.md`
- `docs/OPENCODE-CAPTURE-IMPLEMENTATION.md`
- `docs/OPENCODE-CAPTURE-SPIKE.md`
- `docs/REBUILD.md`
- `docs/REPOSITORY-IDENTITY-PROPOSAL.md`
- `docs/RESPIRE-DESIGN-REVIEW.md`
- `docs/RETRIEVAL-BASELINE.md`
- `docs/SEMANTIC-EXPERIMENT.md`
- `docs/adr/0001-single-database-compatible-evolution.md`
- `tests/capture-evaluation/README.md`
- `tests/capture-expansion-spike/README.md`
- `tests/capture-quality-acceptance/README.md`
- `tests/capture-quality-native/README.md`
- `tests/capture-quality-population-native/README.md`
- `tests/capture-quality-population/README.md`
- `tests/opencode-capture-spike/evidence-1.19.3.json`
- `tests/opencode-capture-spike/evidence-1.19.5.json`
- `tests/opencode-capture-spike/observation-1.19.5.json`
- `tests/opencode-capture/evidence-1.19.5.json`
