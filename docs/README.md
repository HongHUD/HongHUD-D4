# 工程文档导航

日常使用先读[玩家说明](player-guide.md)。接手开发从[工程地图](ARCHITECTURE.md)进入，按任务找到源码，再选[本地构建](development.md)和[验证范围](../test/README.md)。[测试资产与缓存](maintenance.md)说明实验、历史基线、原图和可重建文件的边界。

合并后修复与性能复核见[会话、捕获与装备 OCR](runtime-reliability.md)。[HUD 启动、切回与热卡性能](hud-performance.md)记录本轮计时口径、显存分配、真实原件验证方式及仍待实机验证的部分。

当前指引跟随[手动选择的攻略](player-guide.md#职业和页面识别)。[回放验证](scene-detection.md#手动选择与回放验证)记录选择切换、旧缓存、选角与断线的核对结果。[双槽比较证据](scene-equipment-review.md#当前比较槽位)单独核对。手柄装备对照与零命中攻略卡见[玩家指引](player-guide.md#装备对照与快捷键)。

当前开发命令以以上入口为准。下方验收、性能、专题记录中的命令和行号属于当时的版本。先核对[画面证据规范](scene-detection.md#游戏画面证据规范)和[当前用例清单](../test/overlay/release-cases.json)，不要照搬旧的整组测试命令。

继续游戏画面检测工作，先看[Phase 8 非实机验收与待补项](phase8-validation.md)、[下一步与开发顺序](scene-review-roadmap.md)和[03 遗留项](scene-review-roadmap.md#03-遗留项)。

## 玩家与运行

- [洪哥暗黑4助手使用说明](player-guide.md)（含最低分辨率、巫师附魔角框、[手动选攻略与切换角色](player-guide.md#职业和页面识别)、侧栏巅峰盘、盘名与旋转提示、装备对照、快捷键和误检诊断）
- [Mobalytics 第 16 赛季 79 条字段核验明细](mobalytics-s16-audit.md)
- [五平台构筑导入、部分配置、第 16 赛季多职业原文实测与 74542 回放](import-platforms.md)
- [地狱狂潮蠕虫候选点](hellwyrm.md)

## 开发与运维

- [游戏画面证据规范](scene-detection.md#游戏画面证据规范)（真实截图、客户反馈、[静态原图与连续记录](scene-detection.md#静态原图与连续记录)、回放统计与缺样处理）
- [实机连续采集与离线分析](scene-live-capture.md)（Windows 游戏客户区原帧、隔离采集版、[只记录捕获事件](scene-live-capture.md#只记录捕获事件)、启停与清单校验）
- [Phase 7 · 专属与常驻功能（48～52）](scene-activities-review.md)（战争计划、佣兵、八职业、工匠、大小地图、首领提醒和 F7，[缺项](scene-activities-review.md#缺项)与[复跑方法](scene-activities-review.md#复跑方法)）
- [Phase 6 · 护身符盘、技能与巅峰盘（34～47）](scene-skills-review.md)（七槽核对、实际投入与装备贡献、技能和兵器分配、[局部巅峰盘独立核对](scene-skills-review.md#局部巅峰盘独立核对)、[缺项](scene-skills-review.md#缺项)与[复跑方法](scene-skills-review.md#复跑方法)）
- [Phase 4 · 背包与装备验收（17～33）](scene-equipment-review.md)（背包符文、选槽、[手柄单卡回退与长柄武器对比](scene-equipment-review.md#手柄单卡回退与长柄武器对比)、词条与镶嵌、连续回放及待补实机证据）
- [Phase 3 · 捕获与缩放验收（02、03）](scene-capture-review.md)（失效帧、恢复、高清画面下的技能徽章、实机待验范围）
- [游戏界面识别与定位规范](scene-detection.md#游戏界面识别与定位规范)（识别容错、像素级定位、正式 GPU 对照）
- [总表 03 · 分辨率与缩放适配验收](scene-scale-review.md)（真实样本、亡者低语判页、装备卡回火图标与同名词条、红宝石插槽定位、装备卡淡入与手柄切槽、技能树底栏、徽章与细框、佣兵页面、超宽屏、窗口切换与捕获异常、本机功能验收与运行开销）
- [总表 04 · 键鼠与手柄布局核对](scene-input-review.md)（[共用定位与输入判断](scene-input-review.md#共用定位与输入判断)、[单帧回归](scene-input-review.md#单帧回归)、[焦点与切页](scene-input-review.md#焦点与切页)、[相邻装备图标与卡内图案](scene-input-review.md#相邻装备图标与卡内图案)、[静态读卡与离屏绘制](scene-input-review.md#静态读卡与离屏绘制)、[连续记录与提交时刻](scene-input-review.md#连续记录与提交时刻)、[开销](scene-input-review.md#输入判断与按需搜索开销)、[缺图与未测条件](scene-input-review.md#缺图与未测条件)）
- [总表 08 · 页面分类与任务调度](scene-page-review.md)（[页面共存矩阵](scene-page-review.md#页面共存矩阵)、[任务与结果有效期](scene-page-review.md#任务与结果有效期)、[回放验收](scene-page-review.md#回放验收)、[证据缺口](scene-page-review.md#证据缺口)）
- [历史 Phase 2 · 已停用的职业识别与确认（11～14、16）](scene-class-review.md) · [原角色关联记录](scene-class-review.md#角色与攻略关联)
- [用带注释的 Tag 发布 Windows 便携版](release-highlights.md) · [悬浮层检查](release-highlights.md#悬浮层检查) · [下载文件名](release-highlights.md#windows-下载文件名)

- [场景识别规则与回放范围](scene-detection.md) · [GPU 场景检测](scene-detection.md#gpu-场景检测) · [GPU 回放与计时](scene-detection.md#gpu-回放与计时) · [模板质量与运行容差](scene-detection.md#模板质量与运行容差) · [角色选择界面](scene-detection.md#角色选择界面) · [断线弹窗](scene-detection.md#断线弹窗) · [游戏主界面](scene-detection.md#游戏主界面) · [四项纹理回放结果](scene-detection.md#四项纹理回放结果) · [技能栏定位](scene-detection.md#技能栏定位) · [大地图](scene-detection.md#大地图) · [手动选择攻略](scene-detection.md#手动选择攻略)
- [GPU 任务与按需回读](overlay-runtime.md#同帧计算与回读) · [手动选攻略后的主检测开销](../test/performance/frame-demand.md#手动选攻略后的主检测开销) · [装备与回读对照](../test/performance/frame-demand.md) · [三类面板对照](../test/performance/panel-probes.md) · [D3D12 文字检测、识别与首卡对照](../test/performance/ocr/README.md) · [GPU 试用版](../test/performance/ocr/gpu-build.md)
- [悬浮层运行架构与失效规则](overlay-runtime.md) · [五阶段验收与实测数据](overlay-runtime-validation.md)
- [游戏数据建模](game-data.md) · [技能树分类图标](game-data.md#技能树分类图标)
- [调谐棱柱图标与词缀池核验](prisms.md)

- [双端共享源码和构建依赖](../src/shared/README.md)
- [资源生成与本机实验](../scripts/assets/panel/README.md)
- [测试、离线回放和历史基线](../test/README.md)

- [本地开发与启动](development.md)
- [正式工具面板的网页预览](panel-preview.md)
- [Windows 便携版更新](server-updates.md)
- [发版后手动同步夸克网盘](quark-release.md)

## 计划与验收

- [Phase 8 · 整体验收与维护](phase8-validation.md) · [原图与连续记录回放](phase8-replay.md) · [客户端、导入目录与攻略修订](phase8-season.md) · [Windows x64 便携包](phase8-release.md)
- [游戏画面检测 · 52 项审查总表](scene-review-roadmap.md#52-项审查总表) · [五阶段开发顺序](scene-review-roadmap.md#五阶段开发顺序) · [7 项技术待办](scene-review-roadmap.md#技术待办) · [人工验收与回归基线](scene-review-roadmap.md#验收与回归基线)
- [HongHUD 暗黑核高亮执行总清单](highlight-roadmap.md)
- [装备卡逐项验收](equipment-highlight-todo.md)
- [游戏内统一合成、装备目标卡、重复悬停复用、淡入文字恢复与 OCR 分段实测](card-composition.md) · [单卡方向与项链反馈](card-composition.md#单卡方向与项链反馈)
- [高亮第一阶段试用验收](highlight-phase1-acceptance.md)
- [暗黑核高亮覆盖表](highlight-coverage.md)
- [02 · 双卡实机基线与回放](highlight-baseline.md)

## 性能与历史测量

- [Phase 5 · 悬浮层性能与回归](scene-performance-review.md)（整帧共享、回读顺序、历史 GPU 测量、待机、装备定位与 OCR、[复跑方法](scene-performance-review.md#复跑方法)）

- [活动态抓屏与装备 OCR 实测](active-capture-ocr-performance.md)
- [08 · 装备页预热和双卡识别时延](highlight-equipment-performance.md)
- [06 · GPU 识别诊断与运行路径](highlight-gpu.md)

## 功能说明与回放记录

- [10 职业机制取样和实机检查](highlight-class-mechanics.md)
- [11 消耗品来源和识别边界](highlight-consumables.md)
- [08 · 装备、双卡与整包浏览](highlight-equipment.md)
- [05 标记与反馈验收](highlight-feedback.md)
- [highlight-gems](highlight-gems.md)
- [03 · 从公开配装到悬浮层](highlight-import.md)
- [赛季、非赛季与手柄验收](highlight-input-realms.md)
- [09 背包镶嵌物单枚悬停](highlight-loose-runes.md)
- [11 佣兵人选、技能分支和援兵时机](highlight-mercenary.md)
- [12 巅峰盘与血怒预览回放](highlight-paragon-preview.md)
- [09 装备卡上的符文组合](highlight-runes.md)
- [04 · 画面切换、坐标与目标撤销](highlight-scenes.md)
- [12 技能反馈测时](highlight-skill-cost.md)
- [12 · 技能树与技能栏](highlight-skill-progress.md)
- [09 装备提示卡与 F8 的插槽证据](highlight-socket-cards.md)
- [09 装备插孔、神符与封印的来源验收](highlight-sockets.md)
- [07 · 战争计划](highlight-warplan.md)
