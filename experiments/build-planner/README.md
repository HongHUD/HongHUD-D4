# 八职业面板实验

只在需要复查客户端资源或规划器时打开这里。正式面板见[工程地图](../../docs/ARCHITECTURE.md)和[面板资源](../../scripts/assets/panel/README.md)。实验页面、示例方案和本机导出均不发布，也不作为游戏画面样本。

## 第一次运行

在仓库根目录使用 PowerShell、Node.js 24 和支持 WebP 的 Python 3.11+、Pillow。将 `$client` 设为含 `.build.info` 的游戏安装目录。下列命令读取简中客户端 3.3.1.74542 的本地归档，更新实验目录中的导出。换版本先复核记录布局和引用。

```powershell
$p = 'experiments/build-planner'
foreach ($step in 'extract','library','planner_data','planner_art','formula_data','native_ui') {
    python -B -X utf8 "$p/$step.py" $client
    if ($LASTEXITCODE) { throw $step }
}
node "$p/build.cjs" --serve
```

打开[本机预览](http://127.0.0.1:4178/)。去掉 `--serve` 只生成 `HongHUD.html`。页面依赖同级 `library` 中的字体。改动只在本次页面内保留。

## 按问题复查

以下命令沿用上面的 `$p`。资源库位于 `library/74542_Win64Client_3_3_1/current/`。

| 要查什么 | 运行命令 |
| --- | --- |
| 图集、坐标、语言与引用 | `python -B -X utf8 "$p/verify_library.py"`。用 `node "$p/browse.cjs"` 在本机 4179 端口浏览 |
| 装备、技能、巅峰、佣兵和战争计划 | `node "$p/check-planner.cjs"`。预览服务运行时可用 Python Playwright 和 Chromium 执行 `python "$p/check_ui.py"` |
| 加点与属性估算 | `node "$p/check-formula.cjs"`。演示路径可能不满足前置条件，装备和战斗参数包含示例值，不能作为实机数值 |
| 打包图片与技能图标 | `node "$p/audit-assets.cjs"`。可用 `--preview <已有导出目录>` 读取另一份实验导出。加 `--write` 将两份逐项 CSV 写入仓库的 `.local/planner-audit/` |

用 `catalog.json` 按类别和 ID 找对象，`frames.json` 查图集位置，`report.json` 和 `missing.json` 查覆盖情况。旧索引差异和本版缺图区分处理。静态引用无法确认服务器是否启用。

[实机观察](skill-observations.json)只覆盖 21 个野蛮人修正的图案。其余 158 个分支、6 个默认修正及德鲁伊形态图层仍待实机核对。历史逐项分析见[清理前的实验目录](https://github.com/HongHUD/HongHUD-D4/tree/b2e568a0c4cec5fe8a5635e34666a1a84afa5c21/experiments/build-planner)。
