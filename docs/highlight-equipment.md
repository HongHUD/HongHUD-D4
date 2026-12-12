# 08 · 装备、双卡与整包浏览

## 手柄仓库双剑

2026-12-12。沿用 [02 的 8 个用例、12 侧标注](../overlay_native/tests/equipment-baseline.json)，不改目标、时间窗和顺序。先用独立生成的低清中文标题及 11 种公开伤害增倍词缀复现 OCR 错字，固定代码后跑保留集。装备类型和单双手须完整，伤害类别可缺括号。乘法词缀的附加纠错只接受乘号、数字、百分号齐全且唯一的目录候选。损失区、错槽和歧义不作命中。

[仓库原图](../overlay_native/tests/fixtures/controller-stash.jpg)两轮均恢复左侧类型、右侧类型及力量、资源上限、暴击伤害增倍。原基线每轮 22/27 行，仅修标题为 26/27，补乘法词缀后每轮 27/27，正例 9/9 侧，错槽均为 NoTarget 3/3 侧，未见误亮、超时或可观测闪烁。悬停侧就绪 115.335、115.926 ms，已装侧 253.389、251.940 ms。

| 构建 | 冷 P95 两轮，ms | 热 P95 两轮，ms | 冷超过 300 ms | 热超过 300 ms |
| --- | --- | --- | --- | --- |
| c1913d6 加仓库修复 | 303.772、266.322 | 307.073、271.471 | 1/3、0/3 | 1/6、0/6 |
| 8156a50 加仓库修复 | 272.820、273.979 | 326.254、284.068 | 0/3、0/3 | 1/6、0/6 |

[逐侧结果](../overlay_native/tests/equipment-08-stash-runs.jsonl)可用 [node scripts/check-equipment-stash.cjs](../scripts/check-equipment-stash.cjs) 复算，另传两轮 JSONL 路径可校验整合版。按 [02 顺序](highlight-baseline.md)重跑时将每行 BASELINE 后的 JSON 加入数字 run 1 或 2，依次保存为 JSONL。隔离版悬浮层 release 常规测试 132 通过、11 忽略，另跑 25Cq 双图通过。静态回放测至识别结果正确，未计实机手柄焦点、抓屏和绘制提交。

[整合版逐侧结果](../overlay_native/tests/equipment-08-stash-integrated.jsonl)可运行 `node scripts/check-equipment-stash.cjs overlay_native/tests/equipment-08-stash-integrated.jsonl` 复查。两轮均为 27/27 行，正例 9/9 侧、错槽 3/3 侧，无误亮、闪烁或超时。仓库悬停侧 120.118、122.272 ms，已装侧 254.737、272.152 ms。冷 P50 247.184、263.548 ms，热 P50 156.333、150.640 ms，P95 均为当轮最大值，只有首轮一侧超过 300 ms。release 常规测试 148 通过、17 忽略，另跑 25Cq 双图、铁匠与战争计划离屏反馈通过。
