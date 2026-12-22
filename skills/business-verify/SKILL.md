---
name: business-verify
description: 核验已有业务流程或评审报告的证据、会话独立记录和摘要一致性。适用于检查已有结果是否可信，无需重跑模型。
---

# 评审报告核验

有 discovery 返回路径时，核对 discovery.json 的 added 与 flow.json 的 evidence。分别报告检索命中、实际引用、未命中与截断。核验不证明候选清单完整。

从用户提供的编号或 business-review-mcp 的 `business_list` 定位任务。使用任务编号，勿传绝对路径。多个任务无法区分时先确认。若尚在运行或中断，报告阶段和可用日志位置。

对已完成任务调用 `business_verify`，只传 `run_id`。读取返回的 `flow` 和可选的 `review` 文件，分开报告以下结果。

- 记录核验以 `verified=true` 为准。工具失败时保留错误，不据此断言材料遭篡改，也不自动启动新评审。
- 业务结论取 `verdict`，分别解释 `pass`、`block`、`insufficient` 为通过、阻断、证据不足。零轮且结论为空表示仅生成业务视图。
- 给出任务编号、轮数、关键缺口及报告链接。核验只证明检查范围内的记录一致，不能证明业务完整或真实测试已经执行。
