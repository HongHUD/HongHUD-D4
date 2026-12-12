# 赛季、非赛季与手柄验收

2026-12-12 新增验收范围。保留总清单 04、06–12、14、15 的依赖。每次验收记下角色所在领域、职业、实际画面输入布局、分辨率、攻略与变体、结果及证据。不能从公开攻略的赛季号推断当前角色属于哪个领域，也不能从系统检测到手柄推断游戏已经切成手柄界面。

| 实机组合 | 当前证据 | 待验 |
| --- | --- | --- |
| 赛季 × 键鼠 | [战争计划](highlight-warplan.md)、[装备与符文](highlight-socket-cards.md)、[专精](highlight-class-mechanics.md)、[重连](#断线弹窗与返回赛季)，简中 2560×1440 | 赛季专属入口、其他职业及常驻功能逐项对照 |
| 非赛季 × 键鼠 | [永恒同职业与地图](#赛季独狼切到永恒)、[装备](highlight-equipment.md)、[专精](highlight-class-mechanics.md)、[巅峰](highlight-paragon-preview.md)、[佣兵](highlight-mercenary.md)，简中 2560×1440 | 直接换号复验、异职业、常驻页与赛季差异 |
| 赛季 × 手柄 | 待补 | 实体手柄导航、长按连移、切换比较、换页、切回鼠标 |
| 非赛季 × 手柄 | 待补 | 同一操作链，另查缺页时索引偏移及误亮 |

## 手柄专项

Windows 设备枚举显示 Xbox Wireless Controller、Xbox 控制器与 XINPUT 兼容的 HID 设备状态正常。这些名称可能指向同一个设备。当前电脑操控接口只有键鼠和辅助功能操作，不能主动拨动摇杆或发送手柄按键。按用户要求暂缓实机输入，不改驱动或键位。保留以下独立检查，不能用桌面鼠标移动代替手柄焦点。

- [ ] 04、08、09。对照背包、仓库、商店与铁匠，记录方向键或摇杆焦点、比较对象、左右卡位置、按键提示和插槽。保持鼠标原位连移一排，再回看两件。检查旧高亮撤销时间和闪动。
- [ ] 07、10–12。切页签、切分支、拖动或缩放、打开与关掉提示，核对导航焦点、专精、技能栏、盘门、点数及手柄按键栏是否被遮挡。
- [ ] 05、15。手柄切键鼠再切回，全程核对悬浮层显示、F8 / F9 的可用性、角色切换和切出恢复。按 02 单独统计两种布局的慢事件和误亮。

现有[手柄背包](../overlay_native/tests/fixtures/controller-inventory.jpg)、[手柄仓库](../overlay_native/tests/fixtures/controller-stash.jpg)和[幽暗之城回放](highlight-warplan.md)只支持对应画面与已验坐标，旧图的角色领域未核实。实机项继续保留空框。

### 新页切换回归

2026-12-12 用已有画面离线验证。起点为[野蛮人专精](../overlay_native/tests/fixtures/class/expertise-current.png)、[佣兵主页](../overlay_native/tests/fixtures/mercenary/eternal-mercenary.png)、[技能侧栏](../overlay_native/tests/fixtures/skill-pair-panel.webp)及[巅峰局部](../overlay_native/tests/fixtures/paragon/eternal-zoom.png)。每页分别换到两张 1024 × 576 手柄装备图及一张 2560 × 1440 [手柄幽暗之城](../overlay_native/tests/fixtures/war-plans.png)，再返回。12 组往返的首张异页帧都撤销旧页授权，第二张才确认新场景。三张手柄图分别路由到装备、装备、战争计划，均未误进专精、佣兵、技能或巅峰，不会触发这些新页的标记。两张装备图只作回归，未据其调整参数。

[巅峰选盘](../overlay_native/src/paragon_guide.rs)另有输入切换缺陷。由真实 [25BM 第 5 套起始盘](../overlay_native/tests/fixtures/paragon/eternal-paragon-center.png)的接门进入模拟选盘页，保持指针不动，把红色鼠标按钮换为手柄 Y、B 色块，两次模拟返回相同的「血怒」标题。旧版沿用鼠标关口，手柄页没有可核实的居中关口却提示按 Y，并亮出两个框。现在切换布局时丢弃原关口和标题，手柄须重新确认居中关口。反向切回鼠标同样清除。单独提供已解算的关口后，模拟预览框的 3 px 描边避开 Y、B 色块。旋转或附接提示不指定输入方式。

```powershell
cargo test --offline --locked -j1 --manifest-path overlay_native/Cargo.toml -- controller_pages_revoke controller_picker_cannot controller_picker_requires closed_picker_drains_late_title same_pixels_after_reopening --test-threads=1 --nocapture
```

以上验证了画面路由和合成控件边界，未得到真实手柄专精、佣兵、技能或巅峰选盘的完整配对图，不能证明这些页面在实体手柄切换时的按键、遮挡或动态焦点。普通键鼠图、系统设备名和文件名均不作为手柄证据。

## 领域切换

- [x] 04。同职业经断线弹窗和选角由永恒回到赛季，验证丢弃旧命中，重新识别职业。见[实机记录](#断线弹窗与返回赛季)。
- [ ] 04、08。不经过断线弹窗，直接经角色选择切到非赛季，核对旧卡、职业、状态和后台任务失效。同职业、异职业分开记录。
- [ ] 07、14。比较相同入口。页签缺失或顺序变化时只使用能从画面确认的分支。没有赛季目标的页面不得产生未完成、缺点或可执行提示。
- [ ] 10–12、15。对常驻功能独立验收。切回赛季时检查前一角色的高亮、点数和职业机制没有残留。

## 赛季独狼切到永恒

2026-12-12 在城里从赛季独狼巅峰 34 野蛮人切换到永恒巅峰 266 野蛮人，保持 25BM 第 5 套和同一个悬浮层进程，简中键鼠、2560×1440。两次检查均在切换前收起装备卡，未见旧标记。选择页当前职业变空，实测旧版最近命中仍为装备，进入永恒后继续残留。随后已装头盔单卡正确读到强度 900、普通目标 4/5。未修改角色配置。

- [赛季菜单](../overlay_native/tests/fixtures/realms/realm-season-tabs.png)第一项为赛季，地图中心约 x1076。[永恒菜单](../overlay_native/tests/fixtures/realms/realm-eternal-tabs.png)从藏骨匣开始，地图中心约 x1004。两次地图均无攻略标记。单凭地图差异无法判断其他功能是否可用。
- 从赛季背包返回世界再开全屏地图，首次见职业误变为圣骑士，第二次未复现。未捕到误判的瞬间。[实拍技能栏](../overlay_native/tests/fixtures/realms/realm-season-hud.png)单独回放读作野蛮人，[全屏地图下部](../overlay_native/tests/fixtures/realms/realm-season-map.png)没有技能栏信号。对照在确认[永恒四个武器槽](../overlay_native/tests/fixtures/realms/realm-eternal-weapons.png)后插入两次合成金色资源球，再停在地图 60 秒模拟时钟。旧追踪器第二次改为圣骑士并持续，修复后保留野蛮人。
- [职业追踪](../overlay_native/src/character_class.rs)在打开装备页时立即核对武器栏，完整布局优先于资源球颜色。进入角色选择清空，离开前台重新确认。仅有资源球时仍需间隔采样。部分布局不得建立锁定。[桌面状态](../overlay_native/src/desktop_session.rs)在选择角色、职业变化或返回游戏时丢弃旧命中和问题。无需读角色名称或给桌面新增协议字段。
- release 默认 177 通过、30 忽略。另跑职业 8、场景 9、同方案换号历史与铁匠离屏共 19 项通过。实机换号证据来自修复前，修后复验与跨职业实机仍待补。

## 永恒角色重连与常驻面板

14 时 19 分实测[巅峰盘缩放](highlight-paragon-preview.md)和[已装宝石](highlight-gems.md)，另已核对武器专精。14 时 20 分断线时旧版画面已隐藏，桌面仍留野蛮人与上次巅峰盘命中。接受后返回选角，职业、上次命中和上次错误三项全部为空，重进永恒角色后仅恢复野蛮人职业。这一轮验证了选角清理，断线弹窗本身仍需另测。

## 断线弹窗与返回赛季

2026-12-12 简中键鼠 2560×1440，全程保持同一悬浮层进程和 25BM 第 5 套（revision 5，variant 4）。永恒巅峰 266 野蛮人停在锁定的空雕文槽，状态和最近命中均为 `paragon_locked`。网络自然中断后在点击「接受」前读取桌面会话。记录以下字段，无需保留账号、角色名和聊天画面。

| 北京时间及画面 | state | game_class | last_match | last_problem |
| --- | --- | --- | --- | --- |
| 14 时 53 分 26 秒，网络连接已中断 | idle | 空 | 空 | 空 |
| 接受后，选角 | idle | 空 | 空 | 空 |
| 14 时 54 分 42 秒，进入原赛季独狼巅峰 34 野蛮人 | idle | Barbarian | 空 | 空 |

三处 visible 均为 true，error 和 affix_issue 均为空，屏幕均无上一角色的巅峰标记。新角色随后实读头盔强度 789。此次未复现 14 时 20 分在断线弹窗上的残留。对照 `cargo test --offline --locked --manifest-path overlay_native/Cargo.toml -- scene:: desktop_session:: character_class:: --test-threads=1`，其中包含角色选择、断线时装备仍可见、同方案历史、失去前台和手柄切页。结论限于这条同职业重连路径，未测直接跨职业换号及断线时有未完成读卡的实机情形。
## 手柄双卡上方的已装备横幅

2026-12-12，只用历史 1024×576 手柄背包和仓库两图。两侧卡靠近顶边时，固定在左上角的摘要会压住浅色“已装备”横幅。现在按双卡外沿预留间距，优先靠左，否则避开中部仓库切页按钮后靠右。窄处用两行显示焦点、已装、判断状态和操作提示，强度数值按整段取舍。两边都容不下 176 像素时省略这一条顶部摘要，卡上标记保留。未改变手柄输入和热键。

| 样本 | 按 06 记录的双卡范围 x | 旧长摘要估算压住横幅亮像素 | 新摘要可用范围 x | 仍相交 |
| --- | --- | ---: | --- | ---: |
| pad-bag | 210–643 | 2451 | 14–196 | 0 |
| pad-stash | 66–490 | 2441 | 608–1010 | 0 |

[只读复算](../scripts/check-equipment-controller.ps1)从原图 y=18..37 统计，旧宽用 GDI+ 估算，另查 08 回归记录共 8 侧，并非新录制。DirectWrite 使用实际 HUD 字体验证“无法判断”与 F8、Alt 同屏时 160 像素会折成 3 行。提高下限后，176、182、402 像素各 7 种状态都恰为 2 行且不高于 44 像素。另验上边距安全的双卡、单卡、无足够空间，合并反馈和 F8 共 9 项通过。待接入实际手柄操作，在本机原生分辨率复查焦点切换、按钮、摘要和横幅。

```powershell
./scripts/check-equipment-controller.ps1
cargo test --offline --locked -j1 --manifest-path overlay_native/Cargo.toml -- comparison_summary_clears compact_comparison_status loose_f8 compact_f8 feedback:: --include-ignored --test-threads=1
```

## 资源球动画与职业误判

2026-12-12 16:33:21，永恒野蛮人悬停技能分配页旋风斩，切 25BM 第 3 套时一度报圣骑士。左卡不变、武器布局不可见。重新在同一位置用 WGC 约每 102 ms 采一帧，第一轮 283 帧未复现。第二轮只对前台游戏 PID 的 684 张新帧计票，前台中断的时段不填补。中心始终为 1024，颜色原始误判 12 帧，经过两次确认仍有 11 帧错误，首次误判在这轮的 42,212 ms。

[第一帧](../overlay_native/tests/fixtures/realms/barbarian-flare-0.png)两半金色 96、248，橙红色 253、89。127 ms 后的[第二帧](../overlay_native/tests/fixtures/realms/barbarian-flare-1.png)分别为 96、254 与 253、84，旧版在这两帧上确实报圣骑士。现在仅在两色各占至少 29%、较少的一色达到另一色的八成、两半又分别偏向不同色时暂停投票。不由颜色混合直接判成野蛮人。稳定的另一种资源球仍能切职业，已确认的装备布局仍优先。

`node scripts/check-amber-gold.cjs` 按[原始计数](../overlay_native/tests/realms-amber-gold.json)重算，列为毫秒、左右金、左右橙红、旧单帧与旧确认，B 为野蛮人，P 为圣骑士。调整后 97 帧不参与投票，误报 0 帧，首次确认仍在 587 ms。两张真实图加稳定色合成序列、选角、断线与换场景共 20 项通过。上述为回放，尚缺圣骑士实机反例。

## 单个技能图标的职业证据

2026-12-12 对照[本地技能模板](../data/assets/skill_tree_anchors.json)与 01 采样的[技能目录](https://cloudstorage.d2core.com/data/d4/74415/skills_zhCN.json?env=prod&v=2026120301)。[核验脚本](../scripts/check-skill-icons.cjs)按目录的 `char` 和 `icon` 逐条连接，不读取已加载的配装。八职业共有 194 张 16×16 灰度模板，图标编号和原始像素数组分别全局唯一。目录中 198 个基础技能的图标编号也各不相同。194 项母职业逐项相符，亦无其他职业的 `mods[].icon` 借用这些 194 个编号。

| 职业 | 模板数 | 01 基础技能数 |
| --- | ---: | ---: |
| 野蛮人 | 24 | 24 |
| 德鲁伊 | 26 | 26 |
| 死灵法师 | 23 | 23 |
| 圣骑士 | 24 | 24 |
| 游侠 | 24 | 24 |
| 巫师 | 25 | 25 |
| 魂灵师 | 24 | 24 |
| 术士 | 24 | 28 |

术士的命令艾格罗姆、命令阿博迪安、命令拉利什、命令瓦洛克未进入模板库。基础技能和修饰合计 432 个非空图标编号，含跨职业共用的 58 个修饰图标，另有 185 个修饰无图标。职业证据仅适用于已核验的 194 张基础图标。缺图、普通修饰、不可辨认或候选冲突时保留未知。

每幅模板单独减去均值，按欧氏范数归一化后，计算不同职业之间所有无序模板对的内积。共 16,463 对，取升序下标 `round((n-1)×p)`，中位数 0.329810，p95 0.556502，p99 0.629417，最大 0.766971。以下 7 对达到 0.72。单个高分不能排除其他职业，需要同场比较其他职业候选、确认与对手拉开差距，并检查图标所在栏位是否真实可见。

| 图标一 | 图标二 | 归一化相关系数 |
| --- | --- | ---: |
| 术士·颠覆符印 | 游侠·烟雾手雷 | 0.766971 |
| 德鲁伊·滚石 | 巫师·暴风雪 | 0.736512 |
| 游侠·乱射 | 德鲁伊·粉碎 | 0.730758 |
| 游侠·乱射 | 巫师·暴风雪 | 0.729806 |
| 术士·混沌符印 | 游侠·乱射 | 0.726761 |
| 野蛮人·狂战士之怒 | 德鲁伊·石化 | 0.723218 |
| 德鲁伊·石化 | 巫师·暴风雪 | 0.720245 |

图标之间的离线比较不能代表实机误判率。真实底栏受颜色、冷却遮罩、分辨率、缩放和捕获方式影响，需单验。针对已有 6 张简中技能侧栏及 2 张独立分配页的 48 个底栏位置，以现有 9 组偏移重采样后独立比对全部 194 张模板，头名 0.73987–0.86547，领先第二名 0.10772–0.33793。样本只覆盖赛季和永恒野蛮人，共 7 种不同技能，含重复图标。其他职业的游戏内命中率仍待补实图。

```powershell
node scripts/check-skill-icons.cjs
$env:D4_IMPORT_REPLAY = Join-Path $env:TEMP 'honghud-coverage-20261212'
node scripts/check-skill-icons.cjs $env:D4_IMPORT_REPLAY
node --test scripts/check-skill-icons.test.cjs
```

无参仅核对模板及跨职业相似度。有参另查 01 原始 `dirs.json`。两项测试均通过，覆盖重复基础编号、相同像素、纯色图、错职业、修饰跨职业借用。实机底栏分数另取本机 WGC 帧，不由目录脚本推断。

[48 个位置的独立测量](../overlay_native/tests/skill-icon-scores.csv)保留头两名及最相似的其他职业。实际[职业识别](../overlay_native/src/skill_class.rs)只启用经验证的简中 2560×1440 居中键鼠布局。逐格先查上框和下框的明暗边线，再以 9 个偏移对照全库，相关系数至少 0.72 且领先不同图标至少 0.10。不同格指向不同职业时本次不投票。仅一格可信也可独立投票，不要求技能属于已加载攻略。没有合格图标时仍可用资源球。100 ms 内不重复采样，1 秒内两次职业一致才确认。装备布局已确认时跳过技能和球色，选角、断线和离开游戏重置。判断具体绑定仍需至少三种技能，判断未装仍需读全六格。

赛季与永恒的分配页、永恒技能树初始和平移页各保留一格，轮流留下六个位置，共 24/24 确认野蛮人，另 24 次去下框、24 次去图标均不采信。八职业 194 个合成单图均归属正确，混合最相似两图、同帧跨职业冲突均不用于定职业。地图和断线无投票。release 职业、场景共 24 项通过，另跑一次计时。逐格缓存 70×70 BGRA 共至多 117,600 字节的图像，复用前仍查本帧边框及完整采样区域，不增加 OCR。

| 本机 release 识别部分 | 样本 | P50 µs | P95 µs | 最慢 µs |
| --- | ---: | ---: | ---: | ---: |
| 重读六格 | 100 | 547.7 | 720.7 | 2156 |
| 重读一格 | 100 | 88.1 | 90.7 | 117 |
| 六格静止 | 100 | 4.0 | 4.1 | 6.8 |
| 无底栏地图 | 100 | 0.1 | 0.1 | 0.2 |

初次含模板加载 1,241 µs。上表各组超过 300 ms 均为 0，未包含画面采集、确认间隔、绘制和游戏帧时间。

16:47 前台实测永恒野蛮人，打开技能树遮住资源球，未打开装备。连续两次在该页重新启动隔离版。25BM 第 3 套首次查状态时已是 `Barbarian / locked`。换德鲁伊 25xz 第 1 套重新启动，同为 `Barbarian`，提示 `class_mismatch`，无旧命中。原页换回 25BM 第 3 套恢复 `locked`。两次启动后均等待约 1.6 秒查询状态，此处不推算第一帧延迟。单格隔离是实图回放，实机未改动角色技能。

```powershell
cargo test --release --locked --offline --manifest-path overlay_native/Cargo.toml --bin HongHUD-Overlay -- skill_progress::identity:: character_class:: scene:: --test-threads=1
cargo test --release --locked --offline --manifest-path overlay_native/Cargo.toml --bin HongHUD-Overlay -- skill_progress::identity::tests::class_cost --ignored --test-threads=1 --nocapture
```

## 永恒术士实测与巫师长屏回放

2026-12-12，16:52–16:55，前台 release。选角确认永恒术士巅峰 266，直接开技能树遮住资源球。重新启动隔离会话，野蛮人 25BM 第 3 套报 `Warlock / class_mismatch`，无历史命中；原页切术士 25xA 第 1 套变为 `Warlock / locked`。顶栏报 0/6 同位、变形 1→2、5 项待确认，树上标魔指利爪目标 15/15。未改点或换技能。

- [术士城镇底栏](../overlay_native/tests/fixtures/class/eternal-warlock-hud.png)、[技能侧栏](../overlay_native/tests/fixtures/class/eternal-warlock-tree.png)的第 1、3、4、5 格分别可独立判断。第 4 格颠覆符印上方有充能条，初次隔离时两图均不满足外沿检测。改为在外沿被充能槽占用时还可用下方内沿亮线、阴影和下框交替线验证，两个单格均恢复，遮去整个上框仍拒绝。此改动为事后回放，实机冷启动时另有三格可用。
- [第 2 格](../overlay_native/tests/fixtures/class/warlock-second.png)游戏文字为召唤阿博迪安 15/15。目录中相关条目为命令阿博迪安，未将两名称直接相等处理。[第 6 格](../overlay_native/tests/fixtures/class/warlock-sixth.png)恶鬼轰击 37/15，物品贡献 22。两格在单点采样时均未达标，不能由此推断未装。[炽焰尖啸](../overlay_native/tests/fixtures/class/warlock-fortyone.png)41/15，物品贡献 26。图标识别不使用当前点数或人物名。
- 追加简中居中 2560×1600，以实际边线 1434、1439、1530–1532、1534–1535 校验，缓存每格 78×78。沿用 0.72 与领先 0.10。[巫师头盔](../overlay_native/tests/fixtures/25cq-helm.png)第 1、2、4、5 格可单独确认，[长裤](../overlay_native/tests/fixtures/25cq-pants.png)右半被挡，仅第 1、2 格可确认。多头蛇 0.65068 不够清晰，头盔图第六格暴风雪虽为 0.75809，栏框不清晰仍拒绝。仅回放，不将历史图计入本机 1440p 实测。

沿用上节职业、场景测试，单线程调试版 26 项通过。含 1600→1440→1600、野蛮人换术士、两种职业的 24 次留单格及上下沿遮挡反例。没有手柄独立布局或另五个职业的实机结论。
