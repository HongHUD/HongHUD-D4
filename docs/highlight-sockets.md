# 09 装备插孔、神符与封印的来源验收

2026-12-12 用 01 留存的 10 个公开配装复验导入、桌面缓存、选择与发布。55 次变体选择经正式会话路径送到悬浮层读取，覆盖 8 职业。本文只验方案数据。玩家当前佩戴、套装已激活、孔为空或被锁、符文实际战斗收益都需独立证据。

## 如何绑定

每个方案按 `variant` 取 `variants[i].source.number == i+1`，沿 08 的 `gear_source(target_index)` 找回原始装备键，再读该物品的 `sockets`。装备键可能稀疏。装备名称相同、同一宝石出现两次都保留位置，不按标题去重。只接受同件两孔、先条件再效果、类型和键及图标全部匹配的符文对。孔位反序、缺半、跨件和未知键均不能形成组合。宝石效果通过宿主类型选武器、防具或首饰，类别不确定则不推算。

方案用到相应种类时，顶层 `gearSockets` 共享完整的 44 条符文、63 条宝石目录，可核对异级和非目标。26b0 未用符文。方案内 `charms` 的第 0 位是封印，第 1 到 6 位是神符。`charmCatalog` 仅保留引用的物品、词条、附加和套装。目录按同类全表记录是否同图标及同图同名。图标数字仅用于验证来源，不能直接作画面模板。装备的赫拉迪姆附加与孔内对象、神符附加分开计数。

目录缺失或重复、键或图标不符、未知宿主会使受影响目标缺证。原始数据和无关模块保留，新导入标记为部分，不覆盖完整备份。旧版缓存缺目录仍能读。接近 4 MB 时先舍弃可选目录并给出警告。此次最大导入消息为 374,021 字节。25GM 与 26b0 延续既有部分导入状态，09 未增加实样警告。

## 逐套结果

| 核验范围 | 通过情况 |
| --- | --- |
| 530 件装备 | 530 个原始槽一一对应。93 件符文对，89 件双宝石，197 件单宝石，151 件无指定插入物 |
| 符文 | 186 枚，23 键，41 种有序组合 |
| 宝石 | 375 枚，33 键 |
| 385 个护身符位置 | 48 个封印、270 个神符、67 个空对象。有效对象共 82 键、346 条词条、14 个附加 |

[25BM 第 5 套](https://www.d2core.com/d4/planner?bd=25BM&var=5) 的头盔为策尔加尔，目录 ID 2060618、1969099，条件获得 300 份供品，效果需要 25 份。目录基础说明为 2%，不能据此改写卡上的合成说明。双手剑为莫尼夸。胸、裤各有两颗红宝石 ID 315740，防具效果每颗 +120 点力量。神符第 1、5、6 位属狂战士炼狱，第 2、3 位属赛斯切隆怒火。

同一组合在 25I3 第 7、8、10 套的裤子出现，不得当成头盔目标。25BM 第 2 套的焚炉、命运之拳、血狂神像共用图标 1332695357。25At 第 3 套与 25xz 第 2 套的传奇赫拉迪姆封印同图同名但键不同，缺少进一步证据时保持歧义。

## 复验

[逐套证据](../overlay_native/tests/gear-09-source.jsonl) 每行按公开编号、变体、修订记录。装备数组依次为原始槽键、类型和孔内对象 ID。未指定插入物仅记槽键。护身符数组每项依次为物品 ID、词条 ID 列表、附加 ID、套装 ID，空对象记为 null。哈希覆盖两份可选目录，按字段名排序以忽略对象序列化顺序。文件不包含原始会话、作者正文或本机路径。

无外部样本时可直接执行 `node scripts/check-gear-sockets.cjs` 复算逐套数量与关键对照。常规 `gear_sockets::` 测试使用合成反例，覆盖同名双宝石、反序、缺半、混插、来源编号不符、未知宿主、重复目录及旧缓存。

如有 01 原始采样目录，将 `D4_IMPORT_REPLAY` 指向其中含 `dirs.json` 的目录，并将 `D4_IMPORT_EXPORT` 指向单独的会话输出目录。在仓库根执行以下命令，依次核对目录、导入与发布、逐套导出和悬浮层读取。导出文件只用于本机复验。

```powershell
$env:HONGHUD_PLANNER_FIXTURES = $env:D4_IMPORT_REPLAY
node --test desktop_native/tests/read_build.test.cjs
cargo test --offline --locked --manifest-path desktop_native/Cargo.toml -j 1 public_plans_round_trip -- --ignored --test-threads=1
node scripts/check-gear-sockets.cjs $env:D4_IMPORT_EXPORT
cargo test --release --offline --locked --manifest-path overlay_native/Cargo.toml --bin HongHUD-Overlay -j 1 gear_sockets:: -- --include-ignored --test-threads=1
```

本分支与职业目录合并后复验。Node 全部 44 项、桌面默认 25 项、公开方案往返 1 项和浮层 debug 插孔及跨会话 6 项通过。10 份方案载荷 98,464 至 365,646 字节。55 份会话复算与逐套证据一致，25GM 和 26b0 仍为部分导入。

## 赛季护身符轮盘

2026-12-12，简中键鼠 2560×1440，赛季野蛮人。[原生 WGC](../overlay_native/tests/fixtures/talisman)采用相同的护身符页和多种悬停情况。页面依据「角色」字样和三处特征中至少两处确认，分别是被选中的护身符页签、轮盘顶部金色轮廓和右侧铜饰。背包双卡会挡住下方「护身符」文字，不以该行单独判定。仅露出选中页签时暂停提示，避免调起普通装备扫描。离页、方案切换、隐藏和职业冲突均撤销旧状态。

| 悬停画面 | 有依据的锁标 | 显示边界 |
| --- | --- | --- |
| [首页](../overlay_native/tests/fixtures/talisman/season-talisman.png)、[右上](../overlay_native/tests/fixtures/talisman/season-talisman-lock.png)、[顶部](../overlay_native/tests/fixtures/talisman/season-talisman-top.png)、[中央](../overlay_native/tests/fixtures/talisman/season-talisman-seal-clean.png) | 右上 (2266,415)、下方 (2088,712) 的锁梁和锁体均可见 | 金色短角标贴近锁外沿，不压图心。只计可见锁，不从绿色、金色边框推断其余位置的实物或激活状态 |
| [背包双卡](../overlay_native/tests/fixtures/talisman/season-talisman-compare.png) | 两处锁均被全部或部分遮挡，零标记 | 显示“锁定与已装待核”。离屏检查原来两处标记都已撤销 |
| [第六格长卡](../overlay_native/tests/fixtures/talisman/season-talisman-wide.png) | 两处 | 遮住轮盘顶部，核对页签和右沿 |
| [第十格封印](../overlay_native/tests/fixtures/talisman/season-talisman-seals.png) | 仅右上 | 遮住页签和下锁，核对轮盘顶部和右沿 |

[攻略摘要](../overlay_native/src/talisman.rs)仅在选择变更时从 `charm_target` 建立。封印与神符分列，神符按套装键汇总，非套装名称分列。25BM 第 5 套为先祖赫拉迪姆封印，攻略神符 6 枚包括狂战士炼狱 ×3、赛斯切隆怒火 ×2、焚炉。第 2 套的三个同图标名称不合并。55 套中 48 套有目标，7 套全空。共核对 48 个封印、270 枚神符。调换来源列表位置不会移动画面锁标，封印目录校验失败时神符仍可显示，缺少版本或有效目标时不沿用旧方案。本轮仅验两处锁形和这一种布局，未验其他锁位、缩放、手柄或永恒轮盘。

将 `D4_IMPORT_EXPORT` 指向 55 份桌面会话，运行下列测试。独立调试副本轮盘专项 5 通过，其中包括离屏 Direct2D 复验。场景、反馈、IPC 常规测试 23 通过、2 忽略，桌面 34 通过、6 忽略。

```powershell
cargo test --offline --locked -j1 --manifest-path overlay_native/Cargo.toml --bin HongHUD-Overlay -- talisman --include-ignored --test-threads=1 --nocapture
cargo test --offline --locked -j1 --manifest-path overlay_native/Cargo.toml --bin HongHUD-Overlay -- scene:: feedback:: desktop_session:: --test-threads=1
```

15 时 12 分原版检测实机记录。25BM 第 5 套从已装主手切至护身符时，装备行全部撤下，摘要显示攻略封印和三组神符，两把锁外各有一对角标。移到第九格，摘要保留，两处角标全撤。第六格整页提示意外消失，第十格转为 `equipment_unknown`，误报装备提示框读取失败。补入右侧铜饰后，主仓离屏复测首页、第九格、第六格、第十格，可见锁数依次为 2、0、2、1。仅剩页签和角色字样时隐藏。另验普通装备、佣兵、手柄背包与仓库、战争计划、回火不路由到本页。合入版轮盘专项 5 项和场景、反馈、会话 23 项通过。修后实机与逐卡读数另验。
