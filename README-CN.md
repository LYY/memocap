[English](README.md)

# memocap

[开发指南](docs/DEVELOPMENT-GUIDE.md) · [本地核心基线](docs/LOCAL-CORE-BASELINE.md) · [个人记忆路线图](docs/PERSONAL-MEMORY-ROADMAP.md)。这些提案使用中文书写。下面的指南覆盖当前版本。

memocap 是一个 local-first SQLite 记忆 CLI。它把显式记忆保存到仓库、已挂载 domain 或 universal 位置，并在授权的个人库范围内召回。选中的仓库提供任务上下文和默认写入来源，而不是库召回的边界。

memocap 是独立原生可执行文件，不依赖 Node.js、npm、插件或 OpenCode 宿主。数据库生命周期行为由[模式版本契约](docs/SCHEMA-VERSIONING.md)定义。安装与原生发行验证见 [INSTALL.md](docs/INSTALL.md) 和 [RELEASE-TRUST.md](docs/RELEASE-TRUST.md)。旧远端 HTTP 服务和容器部署已退役；本地部署与运维见 [DEPLOYMENT.md](docs/DEPLOYMENT.md)。

## 安装

选择已发布的 [GitHub Release](https://github.com/LYY/memocap/releases) 及对应平台的原生资产。采用新命名契约的未来发布使用 `memocap-linux-x86_64` 与 `memocap-macos-arm64`，各自附带同名派生的 `.sha256` 清单。已发布的 v0.9.1 和 v0.9.2 仍使用原始资产名 `memocap-x86_64-unknown-linux-gnu` 与 `memocap-aarch64-apple-darwin`。

以下以安装 v0.9.2 为例。安装后续版本时，将 `version` 和 `asset` 同时替换为选定的发布版本及实际资产名。

```sh
version=0.9.2
asset=memocap-x86_64-unknown-linux-gnu   # macOS arm64 使用 memocap-aarch64-apple-darwin
base="https://github.com/LYY/memocap/releases/download/v${version}"
# Linux 上若没有 shasum，使用 sha256sum --check。
curl --fail --location --silent --show-error -o "$asset" "${base}/${asset}" &&
  curl --fail --location --silent --show-error -o "${asset}.sha256" "${base}/${asset}.sha256" &&
  shasum -a 256 --check "${asset}.sha256" &&
  install -m 0755 "$asset" "$HOME/.local/bin/memocap" &&
  memocap --version
```

要求 macOS arm64 或 Linux x86_64。下载的二进制就是完整 CLI，不需要插件、Skill、launcher、安装器脚本或包管理器。数据位置、升级、备份与恢复见[安装指南](docs/INSTALL.md)，发布验证见[发布信任契约](docs/RELEASE-TRUST.md)。

## 本地 Workbench（v0.10）

```sh
memocap web
```

在浏览器打开终端打印的 `http://127.0.0.1:<端口>`。页面资源内置于原生二进制，无需 Node.js、Agent 宿主、登录或配对。Memories、Search、Activity、Analytics 四个页面用于检查当前库。浏览和搜索保持只读；Activity 提供独立的时间范围清理预览和确认操作，永久删除选定活动记录，但不会删除记忆。未记录的历史字段和诊断信息显示为未知；当前不提供记忆编辑器。

这是单用户本地回环服务，不是具有身份认证的网络服务。使用者必须信任能够访问本机的用户和进程；不要通过代理或隧道暴露端口。使用完毕后按 Ctrl-C 停止服务。详见[安装指南](docs/INSTALL.md#local-workbench-v010)。

## 可选 Agent Skill（v0.10）

对于支持 Skill 的 Agent 宿主，将与已安装二进制版本相同的源码 tag 中的 `skills/memocap/SKILL.md` 手动复制到该宿主认可的 Skill 目录。Skill 指导显式保存、独立读回及按别名继续工作，仍通过原生 CLI 执行；它不是自动记忆采集或托管安装组件。卸载时删除手动复制的 `SKILL.md`，不会删除记忆数据或宿主配置。详见[复制与卸载说明](docs/INSTALL.md#optional-agent-skill-v010)。

## 命令矩阵

下表是当前 CLI 表面。位置选择器互斥。`<PLACEMENT>` 为 `repository:<64 位小写十六进制>`、`domain:<DOMAIN>` 或 `universal`。

全局 `--repo <PATH>` 选择一个具体仓库替代工作目录；在召回或 `scope resolve` 中可重复指定，最多八个目标。也可使用 `--repository-id <ID>` 进行显式仅 ID 选择，与 `--repo` 互斥。写入只有一个目标。全局 `--json` 为自动化返回格式 1 回执。包版本、核心模式 `2.3` 和回执格式 `1` 是三个独立身份。

```text
memocap remember [--type <TYPE>] [--tags <TAGS>] [--force] [--id <ID>] [--domain <DOMAIN> | --universal] [--topic <TOPIC>] <CONTENT>
memocap recall [--match all|any] [--limit <LIMIT>] [--type <TYPE>] [--max-chars <MAX_CHARS>] [--library | --placement <PLACEMENT>...] [--domain <DOMAIN> | --universal] <QUERY>
memocap read <ID> --placement <PLACEMENT>
memocap list [--limit <LIMIT>] [--offset <OFFSET>] [--placement <PLACEMENT> | --domain <DOMAIN> | --universal]
memocap forget [--domain <DOMAIN> | --universal] <ID>
memocap organize <page|read|apply|maintain>
memocap scope show
memocap scope resolve --json
memocap scope list --all
memocap scope domain create <DOMAIN>
memocap scope domain attach <DOMAIN> [--before <DOMAIN>]
memocap scope domain detach <DOMAIN>
memocap scope domain list [--all]
memocap scope domain delete <DOMAIN>
memocap scope copy --id <ID> --from <PLACEMENT> --to <PLACEMENT> [--operation-id <OPERATION_ID>] [--note <NOTE>]
memocap scope move --id <ID> --from <PLACEMENT> --to <PLACEMENT> --yes [--operation-id <OPERATION_ID>] [--note <NOTE>]
memocap status [--read-only]
memocap activity list [--writes] [--limit <LIMIT>] [--offset <OFFSET>] [--repository <ID>] [--session <ID>] [--operation <ID>]
memocap activity show <OPERATION_ID>
memocap activity prepare
memocap web
```

`scope domain create` 注册可复用的 domain ID。`attach` 把该已注册 domain 绑定到当前仓库，`--before` 改变其栈位置。`detach` 只移除当前仓库绑定。`list` 显示当前挂载；`list --all` 显示注册表。`delete` 删除未使用的注册项。

无选择器时，`remember` 写入当前仓库范围。`--domain` 要求已挂载 domain。`--universal` 选择 universal 记忆。`recall` 默认搜索整个个人库；`--library` 显式声明该范围。重复 `--placement` 只搜索列出的精确来源，或用 `--domain` 或 `--universal` 选择单个精确来源。这些过滤器互斥且绝不会被扩大。仓库目标提供上下文与默认写入来源，不构成库读取边界。相反，无选择器的 `list` 使用当前可见栈。`forget` 始终针对一个精确位置，默认为仓库。

旧的 `memocap install/uninstall`、遗留 scope 语法、OpenCode 宿主插件、launcher、安装器、未版本化 HTTP 路由、终端菜单、远端 HTTP 服务（`serve`）、远端操作恢复和容器部署已移除。旧远端地址配置会在本地访问前被拒绝。

## 召回、完整读取与权限

原生 `memocap recall` 默认在本地 SQLite 数据库中搜索整个个人库，包括仓库、domain 与 universal 位置。`--repo` 和 `--repository-id` 选择仓库上下文和默认写入来源；它们不会缩小默认读取。使用 `--library` 明确声明宽范围，或重复 `--placement` 限定到精确来源。`--domain` 和 `--universal` 是精确单来源过滤器，不能彼此组合或与其他召回过滤器组合。显式过滤器绝不会被静默替换成更宽搜索。

本地 CLI 访问遵循操作系统账户的文件权限。位置与仓库 ID 选择上下文或数据来源，不是授权规则。读取某条记忆的权限不授予打开其源文件的权限。

使用 `memocap read <ID> --placement <PLACEMENT>` 按精确 ID 与来源读取完整当前正文。原生 `--max-chars` 只保留按相关性排序的完整记录前缀：如果下一条正文（包括第一条）放不下，它和之后的正文都被省略。CJK 召回对当前记忆文本使用有界重叠词法片段。这是词法检索而非语义排序；本构建不包含语义排序。

## 回执、库存与活动

原生 recall 默认 `--match all`；`any` 至少匹配一个规范化词项。结果先在授权搜索范围内排序，再应用结果数与正文大小预算，而不是按位置顺序提升。跨来源共享 topic 不会自动替换或压制另一条记录。仅凭来源不能证明适用性；适用性未知时保留不确定性，并在行动前核对当前权威信息。执行前核对链接的源文档；来源指针不授予文件访问权限。回执暴露目标、发现、已搜索位置、查询词、匹配/返回 ID、完整性、截断、错误和活动结果。

库存独立于默认召回。`memocap list` 与 `status` 中的可见来源计数保留当前可见栈标签和 topic 可见性。完整位置库存需显式使用 `scope list --all`，然后用 `list --placement <PLACEMENT> --limit 20 --offset 0` 获取精确分页行。`status --read-only --json` 检查核心与活动兼容性而不做逻辑写入：不写数据或模式、不初始化或迁移主数据库、不裁剪历史、不记录活动。普通记忆命令如 `memocap list` 使用读写打开，可能初始化缺失数据库或把精确 schema `2.2` 升级到 `2.3`。`activity list/show` 使用只读访问且不准备数据库。SQLite `READ_ONLY` 连接仍可能协调 WAL/SHM 附属文件；普通 WAL 检查不需要所有者快照。`activity prepare` 显式准备本地主数据库：创建 schema `2.3` 或把受支持的精确 `2.2` 升级。准备可能裁剪保留的活动。完整边界见[模式版本契约](docs/SCHEMA-VERSIONING.md)。

活动与仓库提示是保留在主 SQLite 数据库中的运维元数据，不是完整审计日志。召回/注入保留 30 天与 10,000 条事件；写入元数据上限 1,000 条。过期、裁剪或记录失败都可能导致缺口。核心写入成功后即使活动记录失败也保持成功；报告其警告，绝不为了修复历史而重放写入。已存在的 `<core filename>.activity.sqlite` 文件保持不动，不导入其历史。之后的丢弃是在旧写入方静默后由用户单独授权的选择。

## 记忆整理

整理是仅本地功能。旧远端地址配置会在本地或网络访问前被拒绝；整理不会回退到本地存储，也不增加远端整理支持。`memocap organize page` 在报告扫描完成前扫描完整候选集。`memocap organize read` 预览精确 ID、位置、原始内容、建议动作、替换内容、理由、证据与范围。`memocap organize apply` 每次只修改一个已确认分组；在确认具体分组之前不修改记忆。冲突需要重新审查。结果不确定的写入先读回再决定，绝不重放验证。`memocap organize maintain` 以严格 JSON 输入执行已授权的本地维护分组。每个分组原子提交或回滚，并在提交后读回。

确认保留、精炼和同位置合并后，只有已确认事务提交后才把幸存记录标记为已整理。删除移除记录。拒绝、失败、冲突或证据待定的记录保持不变。新记忆和副本初始为未整理；移动和普通编辑保留整理状态。

旧的宿主插件 `/memory organize` 与 `/memory learn` 工作流随插件退役。显式保存使用 `memocap remember`，整理使用上述原生 `memocap organize` 命令。

## 范围与可见栈

`scope show` 打印活动范围、仓库 ID、解析来源以及按持久化顺序排列的已挂载 domain：

```text
memocap scope show
```

当有受支持的 Git remote 时仓库身份保持稳定。有歧义或不支持的 remote 使用 Git common 目录。非 Git 目录使用规范路径。打印的仓库 ID 是不透明标识，不是用户选择的 ACL 或租户名。

Schema `2.3` 把可选身份描述与位置观察与 ID 分开保存。返回的 `repository_context` 以完整仓库 ID 为键；未知描述为 `identity: null`，缺失位置为 `[]`。名称和 remote 可以重复而不合并身份。观察从不证明路径仍然存在，且上下文读取期间从不扫描。描述或检出缺失不会使仓库记忆失效：

```sh
memocap --repository-id 'repository:<64 位小写十六进制>' recall '项目约定' --json
```

`scope resolve --json` 只为权限检查解析显式路径或 ID，不打开存储也不写 Git。目标在每次调用中保持冻结；描述与位置绝不扩大目标。选中的仓库是上下文与默认写入来源，不是默认库召回边界。访问源文件仍需要有效路径和权限。历史数据补全是在发布和本地安装之后单独确认的一次性计划，使用足够时可用的普通接口。

库存与可见性报告使用的可见栈顺序如下：

1. 当前仓库。
2. 按持久化挂载顺序排列的已挂载 domain。
3. Universal 记忆。

这个顺序不约束默认召回：默认召回搜索整个授权库并在预算之前排序。`list` 保留可寻址记录并标注当前 topic/替换可见性。`status` 报告每个来源及总计的可寻址与有效计数。topic 标签可以影响这些库存标注；召回不使用这些标注压制候选。

`--topic` 在位置内标注记录。更新已有记录需要显式 `--id`；仅凭 topic 不会替换其内容。跨位置共享 topic 不复制或删除记录，也不在召回中压制记录。

## 复制、移动与来源

复制与移动需要精确位置。复制保留源记录并创建目标记录。移动保留记忆 ID 而改变其位置。`scope move` 需要 `--yes`，因为它在源位置具有破坏性：

```sh
memocap scope copy --id 7 --from repository:<REPOSITORY_HASH> --to domain:rust/cli --note "共享 crate 指南"
memocap scope move --id 8 --from domain:rust/cli --to universal --yes
```

首次转移写入不可变的首次转移来源。之后的复制或移动事件单独记录在操作账本中。提供或派生的 operation ID 使完全相同的已提交请求在跨进程和挂载变化时保持幂等。重复使用不同请求的 operation ID 会冲突且不产生变更。

## 本地目标

CLI 打开本地 SQLite 数据库且不使用网络。在 `MEMOCAP_ADDR`、`MEMOCAP_URL` 或 `MEMOCAP_ADDRESS` 中设置非空旧远端地址时，命令会在目标解析、Git 配置写入或执行前被拒绝，且不回显配置值。仅设置 `MEMOCAP_TOKEN` 时保持本地目标。

已退役的远端服务和容器部署不属于当前原生 CLI。本地复制/移动指纹、幂等账本、历史来源值和格式 1 回执解码仍然保留。

## 策略边界

CLI 验证仓库 ID、domain 注册表、当前仓库挂载、精确位置与操作指纹。本地 CLI 访问遵循操作系统账户的文件权限。位置与 domain 选择决定数据来源，不是授权。不要把秘密或凭据保存为记忆内容；运行时回执在显示错误文本中遮蔽明显的密码赋值、bearer 值和私钥块，并省略受影响活动的查询词。

## 模式与数据丢失

打开较旧数据库前请阅读 [SCHEMA-VERSIONING.md](docs/SCHEMA-VERSIONING.md)。新数据库使用 schema `2.3`；只有受支持的精确 schema `2.2` 可以升级到 `2.3`，只重建活动表及其所需索引，不改变记忆 ID 或位置。Schema `2.1`、`2.0`、`1.0`、无版本、未知、未来和畸形数据库都被拒绝，绝不重置。升级 `2.2` 前使用 SQLite 备份 API 或其他 WAL 感知方法备份。软件版本变化不是备份恢复；绝不用较旧备份覆盖较新数据。包版本、模式 `2.3` 和回执格式 `1` 是独立身份。

## 对比

| 项目 | 记忆保存方式 | 客户端 |
| --- | --- | --- |
| ClawHub memocap | 值存储 + 陈述校验 | 仅 OpenClaw |
| claude-mem | 自动会话捕获 | Claude |
| agentmemory | 自动捕获，多客户端 MCP | 多客户端 MCP |
| pi-memory | markdown | 仅 Pi |
| 本仓库 | 确认式显式保存 + 全库召回 | 原生 CLI，本地 SQLite |

## 源码构建

在源码检出中本地构建原生 CLI：

```sh
git clone https://github.com/LYY/memocap
cd memocap
cargo build --locked --bin memocap
```
