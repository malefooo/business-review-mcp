---
name: business-metrics
description: 按场景统计纠错率、准确率、矫正率、新增错误与净错误减少率。适用于业务评测统计任务。
---

# 业务评测统计

隔离角色只执行分配的任务，通过 read_materials 和 read_source 查证，不递归调用公开工具。只统计独立裁定的结果。

主会话使用 business-review-mcp。向 business_metrics 传 run_ids 数组。只选择同口径且不重复的评测。分别给出各组、总体的分子和分母。recall 为 hits/bad，precision 为 hits/reported，correction 为 fixed/verified_hits，regression 为 regressed_cases/validated_cases。net_reduction 为 1 减 remaining/validated_bad。未验收不进入矫正分母，null 表示无法计算。列出未完成任务，不能将受控注错的结果外推真实开发。

用 business_metrics 的 run_ids 查询阶段。若已提交，按原编号轮询，直到阶段完成或中断。不要因等待而重复发起模型任务。每一步都在同一个评测编号下保存，使用业务评审目录之外的独立评测记录。记录说明只覆盖预设的检查点。
