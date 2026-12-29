# 面板资源

正常构建只消费 data/ 内成品。执行 `node scripts/assets/panel-assets.mjs --check` 校验成品。
下列命令从仓库根运行，默认在内存中试生成并打印统计。确认来源版本后加 --write 才会写回，逐个执行，最后复查 Git 差异和成品校验。

```powershell
$preview = 'experiments/build-planner'
$library = "$preview/library/74542_Win64Client_3_3_1/current"
node scripts/assets/panel/panel-items.cjs --library $library --dirs <74415快照的dirs.json>
node scripts/assets/panel/panel-mercenary.cjs --library $library --dirs <74415快照的dirs.json>
python -X utf8 scripts/assets/panel/pack-panel-inventory.py --client <游戏目录> --preview $preview
```

前两步更新 panel-meta.json。最后一步使用 Pillow、fontTools 和 Brotli 生成候选资源，调用 Node.js 校验独立职业插画、排序、去重并写回包、索引及清单。只修改元数据时运行 `node scripts/assets/panel-assets.mjs --write` 更新清单。最后运行成品校验。
佣兵目录取自 74415 的 `zhCN_mercenary` 原始字段，版本 2026120301。生成时核对目录摘要、技能归属和 74542 客户端的说明定义，图标打包读取同一份正式元数据。目录变更时先复核版本和映射，回归样本只用于测试。
资源库和其中的 report.json 由[本机实验工具](../../../experiments/build-planner/README.md)导出。生成器复用其中的客户端读取和公式代码。实验界面、客户端和本机导出都不随程序发布。
