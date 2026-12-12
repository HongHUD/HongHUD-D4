# 11 佣兵人选、技能分支和援兵时机

2026-12-12。[第 01 项](highlight-coverage.md)的 10 份公开配装、55 个变体重新经过桌面导入和选择流程。逐份对照原始 `mercenary` 和 [74415 目录](https://cloudstorage.d2core.com/data/d4/74415/mercenary_zhCN.json?env=prod&v=2026120301)。[复核样本](../overlay_native/tests/mercenary-11.json)只留配装号、修订、变体顺序、原始佣兵选择和必要定义。

## 结果

| 证据 | 数量与处理 |
| --- | --- |
| 有主佣兵 | 52 套，拉赫尔 19、苏波 24、瓦尔亚纳 9，共 9 条不同路线 |
| 主选技能 | 260 处明示选择，每套首个为固定特质，其余 4 个共 208 个可交互节点。玩家是否已解锁仍待观察 |
| 援兵及主动技能 | 46 套，其中 37 套同时指定时机。25xA 的 8 套与 26c7 第 1 套未填时机，保留空值 |
| 无援兵 | [25GM](https://www.d2core.com/d4/planner?bd=25GM) 的 5 套和 [25At 第 6 套](https://www.d2core.com/d4/planner?bd=25At&var=6)。后者还留有受控时机，原字段可查，不能单独作为触发目标 |
| 空对象 | [25xz 第 6 套](https://www.d2core.com/d4/planner?bd=25xz&var=6)、[26b0](https://www.d2core.com/d4/planner?bd=26b0) 两套。切到空配置时没有目标 |

| 方案 | 主佣兵与节点，括号内为各自目录 ID | 援兵、主动技能、时机 |
| --- | --- | --- |
| [25BM 第 5 套](https://www.d2core.com/d4/planner?bd=25BM&var=5) | 拉赫尔，骁勇 (0)、震地猛击 (2)、拉赫尔的庇护 (5)、堡垒 (9)、灵感 (15) | 瓦尔亚纳，嗜血 (7)，玩家在战斗中施放任何技能时 |
| [25Cq 第 4 套](https://www.d2core.com/d4/planner?bd=25Cq&var=4) | 苏波，探寻者 (0)、燃烧弹 (2)、茫茫焦土 (5)、爆破炸药 (10)、谈判筹码 (18) | 拉赫尔，堡垒 (9)，玩家受伤时 |

每人 19 个节点，四棵树都重复使用 0 至 18。25BM 的堡垒需要节点 5 或 6 中的一个，与 10 互斥。瓦尔亚纳的主动嗜血是 `Mercenary_BerserkerCrone_Bloodthirst`，技能 ID 1439338、图标 2702495960。被动同名节点 12 的技能 ID 为 1482903、图标 3619402085。只见“嗜血”无法确定支援技能。

## 接口与边界

- [导入器](../desktop_native/src/read_build.js)保留每个变体的原值。仅有选择时按网站公布的 URL 或页面缓存取一次 `zhCN_mercenary`。人选表的实际拼法为 `mecenaries`。以 `skillTree.mercenary` 和 `skills.char` 核对归属，再按完整键联接。原始键有无 `NPC_` 均不改写。超限先舍弃可选目录，解析失败保留配装及上次完整缓存。
- [运行时映射](../overlay_native/src/mercenary.rs)按所选变体调用 `BuildData::mercenary_plan(index)`，返回主佣兵、作者指定点数及分支、援兵、主动技能和可选时机。校验等级、互斥、前置和已分配点数。固定特质不计可操作点。节点的 `left/top` 是网页布局坐标，不能用作屏幕落点。
- `Plan::action(role, owner, node_id, unlocked)` 只在当前界面、人选键、局部节点与解锁证据齐备时给出可操作目标。已锁、解锁未知、同号换人和固定特质均无结果。尚未接入游戏画面。真实雇用与支援页的定位、换人、锁定、已学技能及实际触发仍需独立实测。

## 复验

仓库根目录可直接复算精简样本及目录、缓存与导入错误用例。

```powershell
node scripts/check-mercenary.cjs
node --test desktop_native/tests/mercenary.test.cjs desktop_native/tests/read_build.test.cjs
cargo test --offline --locked -j1 --manifest-path desktop_native/Cargo.toml -- --test-threads=1
```

`D4_IMPORT_REPLAY` 指向 01 的公开页面采集目录，`D4_IMPORT_EXPORT` 指向本轮输出目录，再执行以下命令核对 55 份实际桌面选择与每份原始数据。

```powershell
cargo test --offline --locked -j1 --manifest-path desktop_native/Cargo.toml public_plans_round_trip_through_desktop_selection -- --ignored --test-threads=1 --nocapture
node scripts/check-mercenary.cjs $env:D4_IMPORT_REPLAY $env:D4_IMPORT_EXPORT
```

隔离 debug 版桌面常规测试 32 项通过、6 项忽略，另跑公开导入全量回放通过。当前分支复验 Node 48 项通过，包含逐份对照独立佣兵目录、原始人选与旧投影，以及 Chromium 渲染。悬浮层佣兵 4 项、精简及完整目录核对均通过。完整导入消息最大 401508 字节，25GM 和 26b0 保持部分导入状态。
