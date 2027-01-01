# 游戏数据建模

先查同版本游戏记录。用 SNO 组和组内 ID 关联，保留键名大小写、单位、顺序、空值和引用。界面名称、OCR 位置、用户选择不能代替游戏标识。各站别名与位置编号在[导入层](import-platforms.md)转换。

## 装备对照

[游戏引用表](../data/game-items.json)基于客户端 3.3.1.74542。字段可对照[同版社区解析](https://github.com/DiabloTools/d4data/blob/889e094f956f30355951c9250c7e079a336f62f2/definitions.json)，编号与关系以客户端为准。

| 记录 | 读取规则 |
| --- | --- |
| Item，组 73 | `snoItemType` 指向物品类型。静态的 `nFixedIPowerLevel` 不能填入攻略实例缺失的 `itemPower` |
| ItemType，组 98 | `arBodySlots` 只表示允许位置。戒指的 `[20, 19]` 无法说明当前佩戴在哪一格 |
| Affix，组 104 | 保留重复词缀和未知位置。主威能和嬗变威能分开保存 |
| Aspect，组 128 | `snoAffix` 指向效果。平台的 `Affix_` 前缀仅在导入边界处理 |

[共享模型](../src/shared/build_data/equipment.rs)保留原始槽位和攻略目标下标的对应关系。同名装备、图标复用和跨版本记录均不得仅凭名称合并。`DruidOffhand` 是平台别名，`Crossbow` 和 `Crossbow2H` 却是两个不同的游戏记录。

## 获取途径

[生成器](../scripts/assets/build-equipment-sources.py)将导入目录中的 `dropBoss` 与同版客户端 CoreTOC 和简中 StringList 对照。活动名取自战争计划，首领名取自巢穴任务或角色记录。外部掉落表只能说明推荐来源，不能证明服务器概率或独占掉落。

- 补充目录缺项时按[当季非首领池](https://d4guides.gg/en/loot-table)核对 10 件通用或职业装备，[魔牛之铃](https://d4guides.gg/en/database/items/bell-of-the-bovine)单独关联哞菲斯托。8 条缺少有效来源的旧记录或非装备条目不指派地点。
- `WorldDrop` 单独出现时显示世界掉落，同时有定向来源时优先显示定向地点。通用位置占位符只说明装备种类。目录缺失、标识不符或旧物品无法确认时不编造来源。
- 74542 的 363 个威能均为 `Legendary`。客户端保留旧地下城奖励记录，但[当前获取规则](https://www.icy-veins.com/d4/news/players-realize-aspects-cant-be-targeted-in-lord-of-hatred/)已取消普通地下城固定解锁。仅在确认当季奖励生效后才可恢复这类提示。
- [巢穴首领](https://www.icy-veins.com/d4/guides/how-to-farm-uniques-from-bosses/)有机会掉落神话暗金。[母牛之王冠冕](https://www.duskforge.gg/news/diablo-4-season-16-get-the-cow-king-s-crown-at-level-1)单独核对。按[3.3.1 热修](https://us.forums.blizzard.com/en/d4/t/hotfix-1-december-16-2026-331/274527)区分停用的上季符文之语和正常镶嵌。

面板和悬浮层文字回退读取同一份[离线来源表](../data/equipment-sources.json)。把 `$client` 设为游戏安装目录。只有确认更新才追加 `--write`。

```powershell
python scripts/assets/build-equipment-sources.py --client $client
node --test test/desktop/selection.test.cjs
```

## 更新和验证

- 两端共享模型变更运行[完整检查](../test/README.md)。有真实攻略时，将 `D4_IMPORT_REPLAY` 指向原始目录、`D4_IMPORT_EXPORT` 指向空输出目录。桌面端单独运行 `public_plans_round_trip_through_desktop_selection`，悬浮层单独运行 `exported_effects_follow_every_original_slot`，均使用 `--locked` 和 `-- --ignored`。
- 技能树分类图标来自 Texture 组 44 的 `2DUI_SkillCategoryIcon`，74542 共 23 帧。保留旧攻略使用的 `hub_*.webp` 别名。用 `python scripts/assets/build-skill-icons.py --client $client` 核对，改动后跑 `node --test test/integration/skill-icons.test.cjs`。两份生成器均需要 Python 3.10+ 和 Pillow。
- [棱柱](prisms.md)按客户端配方与选择条件核对。赛季更新需要重查数据版本、别名、缺失值和真实攻略，不能用旧统计代替本版验证。
