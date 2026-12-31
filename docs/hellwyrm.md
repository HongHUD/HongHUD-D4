# 地狱狂潮蠕虫候选点

金圈只表示候选位置。正常游戏时在小地图定位，当前视野没有点位时显示方向箭头。大地图按可见狂潮地形定位。失焦、隐藏或无法定位时撤标。设置 `hellwyrm_minimap`、`hellwyrm_world` 分别控制两个图层，默认开启。

## 集成到安装包

- [内置数据](../data/hellwyrm/)包含 S16 的 7 个区域和 269 个候选点。[构建脚本](../scripts/build/Build-HongHUD.ps1)核对哈希后生成两份尺度索引，ZIP 和 MSIX 核对四个文件。更新前复核[来源与许可](../NOTICE.md)，同步更新构建哈希。
- `zones.json` 中 `origin` 为裁剪框左上角，`size` 为宽高，候选点和传送点使用底图像素坐标。`terrain.bin` 按区域顺序逐行存二值地形，每字节低位在前，各区域补齐到字节。
- 替换时把有权使用的完整数据对放到 `%LOCALAPPDATA%\HongHUD-D4\hellwyrm` 后重启。优先使用有效的本机数据，否则使用内置版本，不混用目录。索引缺失或不匹配时在内存重建。

## 验证

[定位代码](../src/overlay/src/hellwyrm.rs)与[地形匹配](../src/overlay/src/hellwyrm/terrain.rs)分开检查。按[原图回放](scene-detection.md#真实原图逐帧回放)分别核对判页、点位、箭头、图层避让和撤标。缺少真值时只报告观察结果。保留[旧批次及限制](https://github.com/HongHUD/HongHUD-D4/blob/b2e568a0c4cec5fe8a5635e34666a1a84afa5c21/docs/hellwyrm.md)，不复用历史生成画面。
