# 攻略导入

桌面端 WebView2 访问公开站点。在[链接解析](../src/desktop/src/platform.rs)区分配装、文章和方案参数，在[各站适配器](../src/desktop/web/import/)转换字段，再由[导入模块](../src/desktop/web/read_build.js)生成方案。悬浮层只读本机选择。

| 来源 | 读取位置 | 容易出错的地方 |
| --- | --- | --- |
| 暗黑核 | 页面数据与版本目录 | 原编号区分大小写，`var` 从 1 开始 |
| Maxroll | 公开档案、profiles、嵌套装备 | 过滤隐藏方案后按访客顺序从 1 编号 |
| D4Builds | 页面 UUID 对应的公开文档 | `var` 从 0 开始，不猜同名词缀和宝石等级 |
| Mobalytics | `buildVariants.values`、`childrenVariants` | 按 `activeVariantId` 匹配，部分武器只给大类 |
| InfinityBuilds | 页面内公开构筑 | 按 `variant` 匹配，门坐标已旋转，普通节点仍用原坐标 |

## 保存与恢复

按平台和原始标识存储。文章可有多份构筑，先确认构筑，再应用对应的方案参数。保留来源和未识别字段，未知值不填默认映射。只知道技能终点时不生成加点顺序。

导入不完整时，只有该来源同一标识下有完整副本才能恢复。旧请求、取消和失败均不能覆盖新选择。已保存的方案可离线切换。英文切换只替换能按键对应的游戏文本，作者内容和 OCR 对照保留原文。

## 更新目录与复核

- 正常构建读取 `data/import-catalog.json.gz` 和 `data/import-enUS.json.gz`。平台文字快照 74415 与客户端引用 74542 有差异，按[游戏数据](game-data.md)复查。
- 准备 CoreTOC、原始目录和 `verify74542/` 后，用 `node scripts/assets/build-import-catalog.mjs <输入目录>` 先核验。加 `--write` 才更新产物。输入清单见[生成器](../scripts/assets/build-import-catalog.mjs)。
- 设置 `D4_PLATFORM_REPLAY` 为本机五平台快照目录，`D4_PLATFORM_ASSETS` 指向发行目录的 `data/assets`。使用 S16 整批时另设 `D4_S16_REPLAY=1`。分别跑下列两项，缺快照时只跑[常规测试](../test/README.md)。

```powershell
cargo test --locked --manifest-path src/desktop/Cargo.toml platform_panels_offline -- --ignored
cargo test --locked --manifest-path src/overlay/Cargo.toml five_platform_desktop_builds_reach_overlay -- --ignored
```

[原始字段与样本记录](https://github.com/HongHUD/HongHUD-D4/blob/b2e568a0c4cec5fe8a5635e34666a1a84afa5c21/docs/import-platforms.md)可按旧批次追溯。离线快照不能证明当前网站可用或实机识别通过。
