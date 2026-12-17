# 使用后维护

自动捕获已退役。已有记忆和活动历史可以继续查询。

## 使用后维护

这是针对本任务已声明采用记录的自动复核，不是全库整理；全库组织只在用户明确请求时走独立流程，详见 [memory organization guide](https://github.com/LYY/memocap/blob/ad9b6a9d6ff27799fc6ec15a063916dafdfa0ecf/skills/memocap/references/memory-organization.md)。

维护只复核本任务中 agent 明确声明采用的记忆，不把“出现在 recall 结果里”当作已使用。先用真实 `memocap_read` 按精确 `id` 和 `placement` 读取全文；仅当读取成功、记录未改变、backend 为 local 且正文完整时，工具结果才会附上 `maintenance_read`，其中包含 `receipt_id`、`id`、`placement` 和完整正文的 `content_hash`。[工具参数](https://github.com/LYY/memocap/blob/ad9b6a9d6ff27799fc6ec15a063916dafdfa0ecf/plugin/tools.js#L63) [完整读取凭据](https://github.com/LYY/memocap/blob/ad9b6a9d6ff27799fc6ec15a063916dafdfa0ecf/plugin/maintenance/runtime.js#L36) [凭据构造](https://github.com/LYY/memocap/blob/ad9b6a9d6ff27799fc6ec15a063916dafdfa0ecf/plugin/maintenance/usage.js#L19)

随后 `memocap_maintain` 的 `operation: "use"` 必须提供这次读取的 `receipt_id`、相同 `id`、精确 `placement`、相同 `content_hash`，以及 `statements`。每项必须是正文中恰好出现一次的原文引用；最多 8 项，合计最多 800 个 code points。凭据绑定同一任务，只能使用一次，最多声明三条记录。这个声明绑定到实际完整读取，但不证明 agent 心理上依赖了该内容；单纯 recall 可见性也不是采用声明。[use 参数](https://github.com/LYY/memocap/blob/ad9b6a9d6ff27799fc6ec15a063916dafdfa0ecf/plugin/maintenance/tool.js#L5) [精确引用校验](https://github.com/LYY/memocap/blob/ad9b6a9d6ff27799fc6ec15a063916dafdfa0ecf/plugin/maintenance/usage.js#L7) [单任务使用限制](https://github.com/LYY/memocap/blob/ad9b6a9d6ff27799fc6ec15a063916dafdfa0ecf/plugin/maintenance/runtime.js#L51)

审查只看上述采用记录和当前任务实际观察到的用户文字、完整 `read` 或 `bash` 结果；不会为补证启动外部读取。模型审查 child 的工具关闭。复核可判断 `keep`、`unknown`、`update`、`merge` 或 `delete`；观察到的失败只支持该失败，不能据此声称业务成功；后续独立验证可支持修复结果。缺失、404、超时、离线、拒绝访问、时间久远或来源 hash 改变，单独看都不能支持删除。删除要求直接退役证据，且不得遗留独特事实。更新与合并必须保留仍成立的条件、环境和独特信息；这是带引用的模型判断，不是程序能够证明的自然语言真实性。[当前任务证据](https://github.com/LYY/memocap/blob/ad9b6a9d6ff27799fc6ec15a063916dafdfa0ecf/plugin/maintenance/tasks.js#L27) [审查工具边界与规则](https://github.com/LYY/memocap/blob/ad9b6a9d6ff27799fc6ec15a063916dafdfa0ecf/plugin/maintenance/reviewer.js#L9) [结构及证据约束](https://github.com/LYY/memocap/blob/ad9b6a9d6ff27799fc6ec15a063916dafdfa0ecf/plugin/maintenance/assessment.js#L14)

维护决策和跨轮延续中的模型引用只提供 `source_id` 和原文 `quote`。插件核对完整观察的 SHA-256，在原文中唯一定位引文，并生成绑定哈希和 Unicode code point 位置的规范引用。这个规则不改变 `memocap_maintain` 的 `use` 参数或写入授权。[模型引用解析](https://github.com/LYY/memocap/blob/ad9b6a9d6ff27799fc6ec15a063916dafdfa0ecf/plugin/maintenance/quote.js#L10)

同一 parent 的维护证据 frame 只在内存中有界保留：最多 5 分钟、每 frame 不超过 12 条 evidence、64 个 parent、总量最多 1 MiB；累计到第四个 review turn 后不再保存下一 frame。延续还必须匹配同一 goal、object、environment 和冻结 origin，并同时引用当前与先前的完整观察。新真实用户输入会取消旧的 pre-write review 和 worker；只有已完成、仍在界内的证据可能由下一轮重新审查，旧候选或旧 writer 不会复活。[frame 边界](https://github.com/LYY/memocap/blob/ad9b6a9d6ff27799fc6ec15a063916dafdfa0ecf/plugin/maintenance/continuity.js#L15) [连续性要求](https://github.com/LYY/memocap/blob/ad9b6a9d6ff27799fc6ec15a063916dafdfa0ecf/plugin/maintenance/continuity.js#L4) [新输入失效](https://github.com/LYY/memocap/blob/ad9b6a9d6ff27799fc6ec15a063916dafdfa0ecf/plugin/maintenance/tasks.js#L11)

## 持续授权与提交

`memocap_maintain` 只有 `use` 和 `apply` 两种 operation，没有 `propose`。`use` 的完整字段为 `operation`、`receipt_id`、`id`、`placement`、`content_hash`、`statements`。`apply` 只接受 `operation` 与 `proposal_id`。宿主审查可显示短时提案及所需权限 pattern；普通 parent agent/session 不能自行提交提案。`apply` 只接受宿主为当前任务绑定、尚未消费的 commit child 中那一次精确工具调用和提案 ID。没有公共 CLI grant setter，也不会自动安装维护 grant。[工具 schema](https://github.com/LYY/memocap/blob/ad9b6a9d6ff27799fc6ec15a063916dafdfa0ecf/plugin/maintenance/tool.js#L3) [提案生成与过期时间](https://github.com/LYY/memocap/blob/ad9b6a9d6ff27799fc6ec15a063916dafdfa0ecf/plugin/maintenance/reviewer.js#L131) [apply 绑定校验](https://github.com/LYY/memocap/blob/ad9b6a9d6ff27799fc6ec15a063916dafdfa0ecf/plugin/maintenance/executor.js#L21)

持续授权必须是 host 配置中 `permission.memocap_maintain` 对象里的精确 pattern-to-action 映射，值为 `allow`：

```json
{
  "permission": {
    "memocap_maintain": {
      "v1/db:<数据库路径 UTF-8 的 base64url>/placement:<placement UTF-8 的 base64url>/op:update/id:7": "allow",
      "v1/db:<数据库路径 UTF-8 的 base64url>/placement:<placement UTF-8 的 base64url>/op:merge/id:*": "allow"
    }
  }
}
```

Base64url 只是编码，不是加密。pattern 必须以 `/id:N` 或 `/id:*` 结尾，每个 pattern 只有一段 `id:`；实现只把精确 ID 或同一数据库、placement、operation 前缀下的 `id:*` 视为持续 grant，merge 的每个参与记录都必须有匹配 grant。裸 `memocap_maintain: allow`、读取权限或组织工具权限都不代替此 grant。组织工具的 `confirmed: true` 仅用于用户明确请求的组织操作，也不能模拟维护授权。config、parent、agent、session 任一层的有效 deny 都是终态；具备持续 grant 后，提交仍要经过 native `context.ask`，并在 ask 前后重新读取权限和核对 fingerprint。拒绝或权限变化时不换工具、不换目标、不扩大范围。[pattern 生成](https://github.com/LYY/memocap/blob/ad9b6a9d6ff27799fc6ec15a063916dafdfa0ecf/plugin/maintenance/permission-target.js#L22) [持续 grant 与 deny 判定](https://github.com/LYY/memocap/blob/ad9b6a9d6ff27799fc6ec15a063916dafdfa0ecf/plugin/maintenance/permission.js#L11) [原生 ask 与二次检查](https://github.com/LYY/memocap/blob/ad9b6a9d6ff27799fc6ec15a063916dafdfa0ecf/plugin/maintenance/executor.js#L38)

通过支持审查后，宿主最多提交一个原子组。update 保留原记录 ID；merge 只能在同一 placement 内进行，且参与记录和依赖的 snapshot 必须在即时事务中仍完全匹配。冲突会拒绝旧提案；事务提交后会读回结果。实现保证同 placement、snapshot CAS 和单事务合并，不保证模型一定保留了每项独特语义信息。[同 placement 校验](../src/organization/request.rs#L97) [即时事务、snapshot 与合并](../src/organization/apply.rs#L5) [维护组限制](../src/organization/maintenance.rs#L12)

若写入已 dispatch 而 receipt 或读回不确定，状态是 `unknown`，先以安全读操作查明当前记录，绝不重放写入。原生写入成功但 activity 记录失败时，读回仍可得到 `committed` 并附 `maintenance_activity_failed` warning，这也不能重放。`/memory status` 与 `/memory why` 可查看维护状态、原因、调用和尝试计数以及相关 ID。维护的 proposal 状态可能带有待审内容。[读回与不重放](https://github.com/LYY/memocap/blob/ad9b6a9d6ff27799fc6ec15a063916dafdfa0ecf/plugin/maintenance/backend.js#L23) [状态查询](https://github.com/LYY/memocap/blob/ad9b6a9d6ff27799fc6ec15a063916dafdfa0ecf/plugin/operations.js#L175)

## 验证边界

当宿主校验通过时，它能证明的范围仅包括来源绑定、引用 hash/span、权限、snapshot CAS 和事务读回等机械边界符合实现约束。这些校验不证明模型的自然语言判断普遍正确、记忆没有遗漏必要语义或适用于所有任务，也不表示发布、安装或模型质量验收已经完成。
