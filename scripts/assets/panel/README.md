# 面板资源

正常构建只消费 data/ 内成品。执行 `node scripts/assets/panel-assets.mjs --check` 校验成品。
下列命令从仓库根运行，默认在内存中试生成并打印统计。确认来源版本后加 --write 才会写回，逐个执行，最后复查 Git 差异和成品校验。

```powershell
$preview = 'experiments/build-planner'
$library = "$preview/library/74542_Win64Client_3_3_1/current"
node scripts/assets/panel/panel-items.cjs --library $library --dirs <74415快照的dirs.json>
node scripts/assets/panel/panel-mercenary.cjs --library $library
python -X utf8 scripts/assets/panel/pack-panel-inventory.py --client <游戏目录> --preview $preview
```

前两步更新 panel-meta.json，最后一步使用 Pillow、fontTools 和 Brotli 更新 panel.pack 与 panel-index.json。
资源库和 client.json 由[本机实验工具](../../../experiments/build-planner/README.md)导出。生成器复用其中的客户端读取和公式代码。实验界面、客户端和本机导出都不随程序发布。
