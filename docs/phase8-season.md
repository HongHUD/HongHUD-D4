# Phase 8 · 客户端、导入目录与攻略修订

以 `f08d72e` 的 [导入目录](../data/import-catalog.json.gz) 为核对对象。使用 [离线比对工具](../scripts/maintenance/compare-season.cjs) 分开检查客户端内部名、暗黑核目录键、中文名称和攻略方案位置。**两条旧封印词缀键在新客户端已失效，当前导入目录已使用新键。** 本次未改产品数据。以下结果限记录身份和字段变化，不验证游戏效果、实际显示或跨赛季的全部玩法。

## 客户端补丁

输入均为 DiabloTools/d4data 对应版本重新导出的 `json/CoreTOC_flat.json`。以重建提交及 Git blob 核对来源。仅更新解析定义的提交可能仍保留上一版 JSON。

| 客户端与重建提交 | 条数 | CoreTOC 文件 SHA-256 |
| --- | ---: | --- |
| [3.2.1.73552](https://github.com/DiabloTools/d4data/commit/961fe61288f8a03d16d5b08d03d5ece7e13184fb) | 881,520 | `92cbc61273cca15a3674367d7a23d26b6feed83b8090afe61b60f5aab3a428b1` |
| [3.3.0.74415](https://github.com/DiabloTools/d4data/commit/8c3caffd62b1b789c91ee6f13048d412c6a7e24a) | 886,443 | `bb2154050caa0fd5091d92a91bd0cd62dac67ea095450d7e5e6c3f8158147090` |
| [3.3.1.74542](https://github.com/DiabloTools/d4data/commit/889e094f956f30355951c9250c7e079a336f62f2) | 886,443 | `53337579baf1c7fa6f2988ec2f237c7a80cc61eeed4e2a07cd732321c3023ebd` |

按 [SNO 组与 ID](game-data.md) 比对。73552 至 74542 新增 5,479 条、移除 556 条、原空名补齐 6,313 条、非空内部名改变 4 条。后者包括组 104 的两条封印词缀，以及组 42 对应的两条文本记录。单独比较 74415 与 74542，新旧总数相等但新增和移除各 65 条，无改名。两组结果有重叠，不能相加。

## 暗黑核简中目录与正式资源

读取 [73552](https://cloudstorage.d2core.com/data/d4/73552/talisman_zhCN.json?env=prod&v=2026110301) 和 [74415](https://cloudstorage.d2core.com/data/d4/74415/talisman_zhCN.json?env=prod&v=2026120301) 两期公开目录。每期只取下表七个文件。后一期的六组平铺记录及护身符文件来自 74415 路径，正式客户端索引采用 74542。不同来源的版本分别保留。

| 目录 | 旧 → 新 | 新增 | 移除 | 原有 ID 的记录有变化 |
| --- | ---: | ---: | ---: | ---: |
| gem | 63 → 63 | 0 | 0 | 0 |
| rune | 44 → 44 | 0 | 0 | 2 |
| uniqueItem | 380 → 381 | 1 | 0 | 107 |
| aspect | 363 → 363 | 0 | 0 | 32 |
| affix | 1,049 → 1,050 | 1 | 0 | 433 |
| skills | 198 → 198 | 0 | 0 | 196 |
| talisman.charm | 389 → 389 | 0 | 0 | 30 |
| talisman.seal | 12 → 12 | 0 | 0 | 0 |
| talisman.affixes.charm | 113 → 112 | 0 | 1 | 69 |
| talisman.affixes.seal | 277 → 281 | 4 | 0 | 262 |
| 合计 | 2,888 → 2,893 | 6 | 1 | 1,131 |

按目录类别和 ID 计数。同一词缀 ID 和键下的多行按原顺序整体比较，两期各有 21 行重复引用。变化包含说明、顺序及其他字段，不能据此断言游戏数值变化。20 个暗金物品变更中文 `name`，另有两个封印词缀的 `key` 变化，均已计入最后一列。

- 旧目录匹配 73552。把旧键直接用于 74542 时，组 104 的 `2581780` 从 `Talisman_SealAffix_Set_Druid_05_SkillRankBonus_Ravens` 改为 `Talisman_SealAffix_Set_Druid_05_Bonus_Ravens`，`2581784` 从 `Talisman_SealAffix_Set_Druid_05_SkillRankBonus_PoisonCreeper` 改为 `Talisman_SealAffix_Set_Druid_05_DR_Per_Companion`。新目录两项均一致。不能据此把旧攻略的数值或效果套给新键。
- 目录移除了护身符词缀 `Unique_GoldFind`（2666102），74542 客户端组 104 仍有该记录。平台移除和客户端移除分别处理。
- 单独将 73552 的原始目录作为新旧两次输入，仍用 74542 核对后一份，命令返回 1。报告指出上述两个旧键失效、2666102 未收入本版护身符词缀目录、1,131 项已有记录不一致和 6 项额外记录。这是故意沿用旧目录的反例，不列作现版缺陷。
- 正式导入目录中组 29、73、104、111、128、141 的 30,762 项索引对照 74542 无缺项或组别、内部名差异。上述十类未发现缺失的新目录 ID 与键，另有 [生成器](../scripts/assets/build-import-catalog.mjs) 补入的 1 个物品、3 个普通词缀和 6 个护身符词缀，均能关联到客户端。威能和宝石核对平台前缀。技能键属平台别名，只核对 Power 组、ID 和网站键是否保留，未据别名推断技能语义。

完整目录检查只适用于本版生成器。它按类别和 ID 对照全部原始行，保留同一 ID 下的行序和组别。例如 1859231 的“巫师控制”和“野蛮人创新”任一行丢失都会报错。只有两处 `equipType` 使用客户端子类型，分别核对 `FocusBookOffHand` 和 `OffHandTotem`。10 条补入记录按所属目录、键、条数及客户端 ID 核对，不对补入记录的说明和计算公式作结论。正式资源中没有发现未说明的差异。

## 网站攻略修订

将 [第一批公开导出](highlight-coverage.md) 和 [S16 复测导出](import-platforms.md#2026-12-19-第-16-赛季实测) 按暗黑核来源、区分大小写的攻略标识、赛季和渠道配对。5 份均为第 16 赛季 `ptr`，修订号不同，目录地址不变。逐项核对 `variants[].source`，按原始方案序号对照，不把同一位置视为永久不变的方案身份。

| 职业 | 原始修订 → 后续修订 | 方案数 | 来源字段变化位置 |
| --- | --- | ---: | --- |
| 魂灵师 | 1796866212486 → 1797625124867 | 7 → 7 | 2、3、4、7，其中 2、7 的名称也变更 |
| 野蛮人 | 1797043679434 → 1797481018598 | 6 → 7 | 1、2、3 变化，新增 7 |
| 巫师 | 1796994236962 → 1797139025605 | 10 → 10 | 未观察到变化 |
| 死灵法师 | 1796825778368 → 1797596377624 | 4 → 4 | 未观察到变化 |
| 术士 | 1796916701806 → 1797451880672 | 8 → 9 | 8 变化，新增 9 |

共 35 → 37 个位置，8 个原有位置发生变化，2 个新增。这是留存导出的字段对照，未确认每处变化是作者操作还是导入处理差异。没有测网站页面结构变化、另四个平台的跨版本差异，或旧版攻略迁移后的实机显示。护身符套装、其他目录和本轮未读的原始记录仍需单列复核。

本轮只比较完整的暗黑核 v1 导出。按 [导入层](../src/desktop/web/read_build.js) 和 [本地缓存](../src/desktop/src/build_cache.rs) 的字段核实来源，无 `issues`、职业一致、修订非空，并要求有明确的赛季、渠道与覆盖词缀的原始目录地址。逐个目录核对 HTTPS 来源、文件类别和路径。职业、赛季、渠道或攻略标识大小写不同均拒绝配对。导出不记录暗黑核原始网页地址，目录地址只能验证来源格式，不能证明网页内容。固定回归还核对两期共 10 个原文件的 SHA-256、修订、方案顺序和变更位置。

## 复跑

1. 在本地输入目录按上表重建提交下载各自的 `json/CoreTOC_flat.json`，命名为 `toc-73552.json`、`toc-74415.json`、`toc-74542.json`。
2. 在其下建立 `73552`、`74415` 两个子目录。按上方公开目录链接，保留版本路径及查询串，将文件名的 `talisman` 分别换成 `gem`、`rune`、`uniqueItem`、`aspect`、`affix`、`skills`、`talisman`。原样保存为各自的 `<类别>.json`。工具只读，报告含输入 SHA-256。复测历史基线时由[回归测试](../test/integration/season-changes.test.cjs)核对两期目录摘要。
3. 在仓库根目录运行。只给两份 CoreTOC 时可以比较其他版本。不带版本号的 CoreTOC 在完整比对时须通过 74542 文件摘要核对，正式目录的 `build` 也须为 74542。实际传入 74415 作为目标时返回 1。完整比对若发现新旧各自的映射、正式目录或客户端索引缺项和冲突，会在输出报告后返回非零。旧键跨版本失效记在 `oldAgainstNew`，不单独导致退出失败。

~~~powershell
$p = $env:D4_SEASON_SNAPSHOTS
node scripts/maintenance/compare-season.cjs client "$p/toc-73552.json" "$p/toc-74542.json" "$p/73552" "$p/74415" data/import-catalog.json.gz
node scripts/maintenance/compare-season.cjs client "$p/toc-74415.json" "$p/toc-74542.json"
node scripts/maintenance/compare-season.cjs guide $oldExport $newExport
node --test test/integration/season-changes.test.cjs
~~~

`D4_SEASON_SNAPSHOTS` 指向上述输入目录。`$oldExport` 与 `$newExport` 是同一攻略的两个本地导出文件，可用带 `build` 的选择记录或完整攻略。历史攻略回归另用 `D4_SEASON_GUIDES` 指向同时含 `platform-history` 和 `s16-latest` 的留存目录。无外部材料时 3 项通过、4 项跳过，提供本批全部材料时 7 项通过。字段缺失及错配的单元测试只在内存中验证拦截逻辑，不计入实测差异。原始目录、攻略及输出仅留在本机。
