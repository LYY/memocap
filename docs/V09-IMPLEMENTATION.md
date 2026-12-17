# 0.9 实施手册

起点是 `ad9b6a9` 的 0.8.0 源码及本 PR 文档。合入文档后从包含它的最新主线开始。
目标是在没有 OpenCode、Node 和后台服务的机器上运行一个本地二进制。开发机仍用 Node 24 运行评测。
按 A 到 F 拆分变更。每步都应独立通过当时的 CI，提交说明中列出已完成的编号、测试结果和未决项。
本手册只描述将来的实现。移除支持只涉及项目维护的代码和发行资产，保留现有安装、用户配置、历史包及数据库。

## A　先保存可比较的证据

在未裁剪的 0.8.0 源码根目录执行。需要 Git、Rust stable、Node 24 及 0.8 的开发依赖。临时目录只供本次 A 和 A1 使用。中断后可从 `ad9b6a9d6ff27799fc6ec15a063916dafdfa0ecf` 的独立 checkout 重建旧程序，再在含 A1 脚本的分支上指定该程序。后续验收直接从 Git 获取预期结果。

```sh
set -eu
evidence="$(mktemp -d)"
echo "$evidence"
git rev-parse HEAD
cargo build --locked --bin memocap
cp target/debug/memocap "$evidence/memocap-08"
"$evidence/memocap-08" --version
node --test tests/retrieval-evaluation/scoring.test.mjs
node scripts/evaluate-retrieval.mjs --binary "$evidence/memocap-08" \
  --split tuning --query-mode raw --output "$evidence/raw-08.json"
node scripts/evaluate-retrieval.mjs --binary "$evidence/memocap-08" \
  --split tuning --query-mode plugin --output "$evidence/plugin-08.json"
```

`raw` 仍加载 `plugin/protocol.js`、执行 `validateMemories` 和 `referenceBlock`，并发送 `--targets-json`。两份报告都保留作历史对照。下一步用**同一份新脚本**运行旧、新二进制，隔离宿主差异。

### A1　先实现 CLI 对照脚本

在 `scripts/evaluate-cli.mjs` 增加纯 CLI 路径，复用 `scripts/evaluate-retrieval.mjs` 的隔离环境、冻结文件校验、合成库播种和逐条读回。用 `tests/retrieval-evaluation/cli.test.mjs` 验证以下契约。

1. 接受 `--binary`、`--split tuning` 和 `--output`。仅依赖 Node 内置模块和冻结语料。清除继承的 Git 和 Memocap 环境，使用独立 HOME、临时数据库与 A/B 目录。失败显示 case ID 和退出状态，清理仅限自身创建的目录。
2. 按原顺序播种，建立真实 ID 到语料逻辑 ID 的映射。每个查询以原始 prompt 调用 `recall --repo <A或B路径> --match any --limit 3 --max-chars 6000 --json`，保留用例的 `--universal` 等显式约束。不要引入插件预处理、引用块或隐藏参数。
3. 输出 JSON，顶层含 `binarySha256`、`packageVersion`、`fixtureFreeze`、`cases`。每个 case 保存 `id,status,queryTerms,candidates,returned,complete,truncated,selectorLeakage`。有序数组用逻辑 ID。`complete` 逐条对照原文，缺少候选可见性记为 null。未知 ID、播种读回不符、用例丢失或选择器泄漏均失败。
4. 增加 `scripts/compare-cli.mjs`，接收两份报告路径。语料哈希或 case 集合不同直接失败。逐项比较上述 case 字段，打印变化的 ID、字段及前后值，差异退出非零。独立测试要故意交换排名、制造截断和漏掉空结果用例，证明比较器会拒绝。临时路径、时间与二进制指纹只作追溯。

以下命令在 A1 完成后可用。先跑旧版两次排除不确定排序，再将旧版结果作为后续比较基准。0.9 不调整算法，不使用留出集选择参数。

```sh
node --test tests/retrieval-evaluation/cli.test.mjs
node scripts/evaluate-cli.mjs --binary "$evidence/memocap-08" --split tuning --output "$evidence/cli-08.json"
node scripts/evaluate-cli.mjs --binary "$evidence/memocap-08" --split tuning --output "$evidence/repeat-08.json"
node scripts/compare-cli.mjs "$evidence/cli-08.json" "$evidence/repeat-08.json"
```

把脱敏、去路径的预期 case 字段和生成依据提交到 `tests/retrieval-evaluation/cli-08.expected.json`，让干净 CI 无需下载旧程序。原评分器、语料和冻结文件保持原样，历史插件运行器及其协议测试随旧插件退役，旧报告注明复现提交。

预期文件与报告共用 `fixtureFreeze` 和 `cases` 结构，包含 `formatVersion`、`split`、`budget`、`queryMode` 及生成用的 `sourceCommit`、`binarySha256`、`packageVersion`。比较器拒绝不同格式、语料、切分、预算、查询模式、重复或缺失的 case ID。跨版本允许生成信息不同。预期文件只保留逻辑 ID，排除时间、路径与随机操作 ID。A1 的 CI 从干净 checkout 跑 E 步，移走本地 A 的产物仍须通过。重新生成只能用旧提交和已复核脚本，记录原因、变动用例与差异，不能用待测输出覆盖预期。

## B　固定本地 CLI 的兼容边界

同步落实[基础凭据保护](design/PRIVACY.md)和 B05。保留普通业务编号和错误码的查询行为，不引入业务标识分类器。凭据拦截单独测试，不能通过重写 A1 的冻结期望消除差异。

B 只增加覆盖并合并普通命令的分派。`ui`、`serve`、远端 `operation status` 继续走原入口，直到 D。隐藏参数的退出测试随 C 合入，避免旧插件和新 CLI 在中间版本失配。

先给 `tests/cli.rs`、`tests/json_receipts.rs` 和 `tests/readonly_inspection.rs` 增加文本与 JSON 成对测试。先记录旧行为，再按下表修改。禁止在真实用户库上运行写测试。

| 操作 | 0.9 行为 | 必测失败或边界 |
|---|---|---|
| `remember`、`read`、`list`、`forget` | 保留类型、标签、topic、按 ID 更新、归属及分页 | 错误归属不得读写其他记录。失败返回非零及结构化错误 |
| `recall` | 保留默认全库、`all/any`、显式范围、排序与字符预算 | 空结果、跨仓、超长首条、中文、代码符号 |
| `scope` 全组 | 保留 ID 解析、挂载、copy/move、精确选择 | 嵌套及 detached 工作树，重复操作 ID，冲突和确认 |
| `status`、`activity list/show/prepare` | 保留逻辑只读和显式准备的区别 | 不存在的库、2.2、2.3、未知版本、历史 capture 记录 |
| `organize` | 保留本地快照、依赖检查、事务和读回 | 并发更改拒绝，不能部分提交同组操作 |
| 无参数、`ui` | 无参数打印帮助且退出零，`ui` 返回参数错误 | 无 TTY、无数据库也能查看帮助 |
| 隐藏输入 | 保留 `--caller-json` 供来源记录。A1 和宿主移除后撤下 `--targets-json` 与 `activity record` 外部入口 | 先迁移需要这些入口的测试到核心 API。保留历史事件校验和读取 |

`src/main.rs` 保持输入解析。`src/commands.rs` 将本地请求统一交给 `commands/observable.rs`，保留 `commands/organization.rs` 的独立分派。普通命令现在在前一个条件已进入 observable。删去重复匹配和 `run_scoped` 前，核对 `commands/{domain,scope,recall}.rs` 中仍被引用的辅助函数。共用一次执行结果，文本由 `observable/render.rs` 展示。测试每次写命令只产生一次核心变更。

## C　替换发行链，移除宿主与 Windows

这组编辑需要一起通过 CI。先在分支上完成替代断言，再删除被替代的入口。保留 Linux x86_64 与 macOS arm64 两种原生产物，继续在两平台构建和测试。

| 位置 | 具体修改 |
|---|---|
| `src/lib.rs`、`src/hosts.rs`、`tests/hosts.rs` | 去掉 `hosts` 导出、`SKILL_GUIDANCE` 的 `include_str!` 及 `skill_markdown` 消费者，再删旧 Skill 文件。检查 `tests/*docs_contract.rs` 等编译期引用 |
| `plugin/`、`skills/memocap/`、`lib/` | 先把学习预览、否定条件、读回、预算、权限拒绝等用例转为后续验收样本。删除旧宿主注册、策略与实现。保留独立的 Rust 整理与历史 activity 测试 |
| `bin/`、`scripts/setup*`、`scripts/install.sh`、`scripts/install.ps1`、根目录 npm 清单及锁 | 删除 launcher、安装及配置写入逻辑。评测 `.mjs` 继续直接运行。保留 Cargo 清单与锁，更新产品描述 |
| `.github/workflows/ci.yml` | 两个矩阵都删 Windows。去 npm 缓存与安装、宿主集成、专用 evidence 上传。保留 Rust 检查、actionlint、原生构建。将 `package-contract` 改为原生产物校验及 CLI 对照，替换 `scripts/test-node-contracts.mjs` 的调用 |
| `.github/workflows/release.yml` | `validate` 从 Cargo 元数据校验 tag。`binaries`、`release` 同时改目标、期望文件、数量和白名单。移除 `registry`，保留来源提交校验、同名产物冲突拒绝与 SHA-256 读回。替换 `scripts/check-release.mjs` 的 npm 假设 |
| `tests/ci_package_contract.rs`、`release_identity.rs`、`release_workflow*.rs`、`tests/support/release*` 和 Node 发布测试 | 先改为验证双平台、缺失校验和、错误版本、错误来源与重复发布。仅退役 npm/Windows 专属断言。保留独立的发布安全断言 |
| `tests/` 其余用例 | 按依赖检查 `plugin-*`、`opencode-*`、`maintenance-*`、`setup-*`、`launcher*`、`packaged-*`、`host-*`、`windows-*`。原生行为移到对应 Rust 集成测试，纯宿主行为随功能退出。不能按扩展名整批删除 |

删除 `package.json` 前，将 `tests/schema_docs_contract.rs` 中的包版本来源切换到 Cargo。删除 `compose.yaml` 前，先拆分 `tests/scope_docs_contract.rs` 里的 `COMPOSE` 编译引用与相关断言，保留独立的 scope 文档检查。

逐项检查 `git ls-files` 清单。仓库内个人 `.opencode` 目录不在清理范围。同步更新 `AGENTS.md` 的宿主与发布约束、双语 README、安装和信任说明。更换分发方式不触发任何发布、撤包或凭据修改。

## D　去掉菜单并安全退出远端服务

按[文件处置矩阵](V09-CUT-MATRIX.md)核对候选路径和测试迁移。远端退出分为源码裁剪与实际数据切换。可以在隔离测试库开发移除补丁，实际切换按下表记录证据。

| 顺序 | 只读检查 | 通过条件 |
|---|---|---|
| D1 | 在原来启动 CLI 的环境运行 `command -v memocap` 和 `memocap --version`。另查旧启动脚本、宿主配置、服务和容器挂载中是否配置地址。记录版本、配置来源和是否设置，不记录凭据或完整 URL | 区分已安装命令、包管理器 shim 与本次构建。保留旧程序和原始配置副本 |
| D2 | 依次检查 `MEMOCAP_ADDR`、`MEMOCAP_URL`、`MEMOCAP_ADDRESS` 的首个非空值。无地址时，`MEMOCAP_DB` 优先，其次 `MEMOCAP_DATA_DIR`，最后为 `MEMOCAP_HOME` 或用户主目录下的 `.memocap/memocap.db` | 已知哪些入口选本地、哪些入口选远端。存在地址但缺 token 时报告配置不完整 |
| D3 | 对本地库在无远端地址的隔离环境运行旧版 `status --read-only --json`。对明确授权的原远端按旧配置运行相同检查，核对 `backend` 和库状态。只读检查已有 `activity list --writes`、保存的操作回执和未完成的恢复句柄 | 历史 remote 记录只能证明过去使用过。活动有保留上限，空记录不能排除未完成操作 |
| D4 | 有未决远端 copy/move 时，使用原配置及旧版 `operation status --recovery <handle>` 核对结果，逐项对照来源与目标记录。保管句柄时避免进入日志 | 记录已提交、未找到或未知。未找到时先核对实际归属和目标库，结果不明时禁止重放 |
| D5 | 停止旧写入方，在权威库所在端做 WAL 感知备份，独立路径恢复并按 F 步对比。只有服务端能直接访问远端数据库 | 无在用远端且无未决操作，或已将权威数据验证迁至本地，才切换个人安装。双库冲突、远端失联或恢复失败时保留旧访问路径和备份，继续其他隔离测试 |

记录检查日期、旧版本、入口类别、本地或远端、未决数、恢复结果、切换结论。端点、凭据、记录内容和个人路径只在用户环境处理。以下 D-remote 的完成状态以这份记录为准。

[ADR-0002](adr/0002-personal-engineering-memory.md) 已确认移除远端功能。以下检查决定何时能安全切换。0.9 保持原 placement 和默认全库检索，不增加 Workspace、身份迁移或强制分组。

1. 移除 `src/tui.rs`、`src/tui/` 和 `Ui` 路由，撤下 `ratatui`、`crossterm`。`status`、`scope list --all` 和精确 `list` 仍须覆盖以前能浏览的库存。
2. 单独确认当前有效目标、是否有远端权威副本及未决 copy/move。**无法确认时保留整个远端功能组，标记 D-remote 未完成。** A、B、C、菜单及本地测试均可独立开展。禁止因当前 shell 没有地址变量就推断远端为空。
3. 确认本地为唯一数据源后，先在 `src/config.rs` 添加三种旧地址的非空拒绝逻辑，在 `commands::run` 的目标解析、Git 配置写入及 `organize` 分派前调用。只设置 token 时保持原本的本地选择。错误不得回显地址或凭证。测试逐个设置 `MEMOCAP_ADDR`、`MEMOCAP_URL`、`MEMOCAP_ADDRESS`，执行写入和整理，确认非零、未创建库、未改变 Git 配置。
4. 删除 `Serve`、远端 `operation status`、`Target::Remote` 和客户端、服务端分支。覆盖 `src/{server,remote}.rs`、同名目录、`commands/remote.rs`、`operation/recovery.rs` 的 `RecoveryHandle` 依赖，以及 `src/lib.rs`、`operation`、`observable` 的路由。保留本地 copy/move 的指纹、幂等账本、已存远端来源值及历史回执解码。
5. 移除容器部署文件和专用 HTTP 测试。拆开 `exact_read`、`explicit_targets`、`repository_identity` 中的远端子模块，保留其本地用例。用 `cargo tree --depth 1` 和调用点确认后撤下 `tiny_http`、`ureq`，保留 Git 地址解析需要的依赖。更新锁文件，避免无关升级。

## E　用隔离库验收

从仓库根目录在每轮构建后运行。脚本使用临时目录，输出证据路径，保留给本次对比。它也适用于 0.8 的本地命令。

```sh
set -eu
cargo build --locked --bin memocap
env -i PATH="$PATH" BIN="$PWD/target/debug/memocap" sh -eu <<'CHECK'
export HOME="$(mktemp -d)"
export MEMOCAP_DB="$HOME/probe.db"
echo "$HOME"
cd "$HOME"
mkdir A B
"$BIN" status --read-only --json
test ! -e "$MEMOCAP_DB"
"$BIN" --repo "$HOME/A" remember "ProbeOrbit 仓库隔离" --json
"$BIN" --repo "$HOME/B" recall ProbeOrbit --json
"$BIN" --repo "$HOME/B" recall ProbeOrbit --universal --json
"$BIN" scope list --all --json
"$BIN" activity list --writes --json
CHECK
```

依次应看到未初始化、插入成功、B 全库命中 A 的同一 ID、仅 universal 为空、库存含 A、写入活动可查。用 `tests/library_recall.rs` 和 `tests/exact_read.rs` 固化这些断言。A1 完成后，在任意干净 checkout 的根目录执行以下检查。

```sh
set -eu
evidence="$(mktemp -d)"
echo "$evidence"
cargo build --locked --bin memocap
cargo fmt --check
cargo clippy --locked --all-targets -- -D warnings
cargo test --locked
node --test tests/retrieval-evaluation/scoring.test.mjs tests/retrieval-evaluation/cli.test.mjs
node scripts/evaluate-cli.mjs --binary target/debug/memocap --split tuning --output "$evidence/cli-09.json"
node scripts/compare-cli.mjs tests/retrieval-evaluation/cli-08.expected.json "$evidence/cli-09.json"
cargo build --release --locked --bin memocap
```

评测报告采用独立文件名，重新运行使用新目录。双平台 CI 对构建后的真实二进制运行隔离检查。另测 `ui`、已撤销参数、`serve` 和远端配置的预期拒绝，后两项只在 D-remote 完成后启用。

## F　切换与回退

- 在临时目录验证下载文件名、SHA-256、`--version` 和 `command -v memocap`。检查旧包管理器 shim 是否抢占 PATH。保留可执行的旧程序和配置清单。
- 停止旧写入方，按[单库契约](SCHEMA-VERSIONING.md)做 WAL 感知备份，在独立路径恢复。对副本先只读检查，验证 2.3。2.2 只报告需要升级，须独立执行已授权的准备流程。异常结构立即停止。
- 在副本上按 [数据对比清单](LOCAL-CORE-BASELINE.md)核对内容与历史。真实库只在切换获授权时操作。遇到差异保留现场和新写入，回退程序并在副本诊断，禁止覆盖真实库。
- 发布说明逐项记录 A 到 F 状态、D-remote 的结论、两平台构建结果、CLI 对照差异及恢复验证结果。发布另行执行。仅完成裁剪时保持 0.9 的 schema 和检索语义，下一步从[迭代任务](ITERATION-BACKLOG.md)的 10A 开始。
