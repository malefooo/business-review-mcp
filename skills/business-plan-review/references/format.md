# 方案与评审清单

使用 business-flow 校验过的 flow.json，对照独立封存的 flow.sha256。另存初审验收清单和原文。plan.json 为修改编号到非空方案原文的映射，不要润色或丢弃有问题的修改。review.json 包含以下字段。

- flow_sha256、plan_sha256 是两份输入文件原始字节的 SHA-256。重跑前对照原有封存记录。摘要用于发现输入漂移，不能证明来源真实性。
- nodes 按流程节点编号索引，edits 按修改编号索引。两边必须完整，links 数组必须相互引用。漏改、多改可以没有对应项。每条写 reason 说明因果，check 写反例与期望或最小修正，refs 引用证据编号，status 使用 ok 已覆盖、reuse 已确认可复用、missing 遗漏、wrong 错改、extra 多改、unknown 待证。
- tests 按需求编号填写可执行的输入、操作和预期。verdict 遇遗漏、错改、多改为 block，否则有 unknown 或关键 gaps 为 insufficient，其余 pass。结构校验成功与业务通过分别报告。

```bash
python3 scripts/validate_review.py "$OUT/flow.json" "$OUT/plan.json" "$OUT/review.json"
```

向用户展示阻断项、证据和待定问题。若无法获得可信基线，仅输出初步意见和缺口。
