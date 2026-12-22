# 交付约定

在本次任务的独立输出目录放置 flow.md 和 flow.json。证据、覆盖及缺口内嵌 JSON，避免多个清单不同步。Markdown 使用相同节点编号画三张 Mermaid 图。差异图注明新增、修改、删除和复用。附组件清单、失败与恢复路径、检索范围和未决问题。

JSON 对象用 UTF-8 编码，字段如下。

- request 为原始需求。requirements 为编号到验收行为的映射。gaps 为关键未决问题字符串数组。
- evidence 为证据编号到对象的映射。repo 是工作区直接子目录，commit 为完整 Git 提交，path 是仓内路径，start 和 end 是从 1 开始的闭区间，sha256 对 git show 输出的原始行求摘要，保留行末换行。仅在受信任的本地仓库执行。数据库运行态和真实测试另标证据来源，不能用源码代替。
- nodes 按字母开头的节点编号索引。每项包含 component、input、output、failure、reason、current、target，分别说明组件、输入、输出、失败、变更理由、现状和目标。action 取 add、modify、remove、reuse、verify 之一。新增的 current 和删除的 target 为 null。refs 引用证据编号数组，needs 引用需求编号数组。
- current 和 target 分别为有向图。starts、ends 是节点编号数组。edges 是三元数组的列表，每项为起点、终点、条件。包含分支、汇合及失败出口。检查每个节点从入口可达且可到达终点。仅靠连通性无法证明资金守恒或权限正确。

在技能目录执行以下命令。摘要单独保留于评审上下文，已冻结文件不得直接覆盖。
```bash
python3 scripts/validate_flow.py "$OUT/flow.json" "$WORKSPACE" > "$OUT/flow.sha256"
```
