# 发布 Windows 便携版

普通发版只准备一个版本号和一份公告。GitHub Release 和官网历史共用标签注释。稳定版的签名更新清单携带同一份公告，GitHub API 限流时官网仍可读取。预发布不会更新官网或夸克。

## 首次设置

- 先让[官网](https://github.com/HongHUD/honghud-web)上线 `/api/releases/latest` 和 `/api/releases/history`。检查[更新签名与密钥](server-updates.md)、[夸克授权](quark-release.md)。未配置接收服务时不发送[质量统计](quality.md)。配置后，新安装和没有历史选择的资料默认开启，发布前按[接收服务清单](quality.md#接收服务)核对新版用途、处理地区、保留时间、关闭入口与停收演练。
- 确认准备发布的 PR 已获负责人同意并合入主线。在 Actions 的 **Release HongHUD-D4** 选择 main 和计划版本试构建。手动运行只生成测试包。检查启动、更新、ZIP 结构与[悬浮层发布检查](../test/README.md#悬浮层发布检查)。

## 每次发布

1. 在 `.local/release-notes.md` 写 UTF-8 公告，最多 16 KiB。第一行写标题，接着每行一个玩家可见的变化。用 `###` 标出兼容性提醒。如有英文，在单独一行 `## English` 后另起标题和正文。只用文字和链接，不放 HTML、图片、日志、账号或内部记录。
2. 在仓库根目录用 Node.js 24 运行下方命令，用本次版本替换示例。它会先更新远端引用，再显示 `origin/main` 的提交、公告和本次发布命令。不会创建标签。
3. 确认该提交就是验收过的版本，且本次发布获准，再执行输出的 `publish` 命令。提交、版本或公告变化后须重新预览。已存在的标签不覆盖。
4. 检查构建产物和标签指向，再审批 `server-updates` 环境。稳定版发布后，`verify-public` 核对官网版本与公告、便携版更新源的签名清单和包大小、GitHub 校验文件及 ZIP 实际字节。
5. 官网检查通过后，在已授权的 Windows 机器上运行 `sync-quark`。只补传该版本缺失的文件。首次使用和断线恢复见[夸克同步](quark-release.md)。

```powershell
node scripts/release/release.cjs plan v1.2.3
```

发布后可随时只读复核。官网缓存可能需要约三分钟刷新。检查失败只重跑核对，**不要重复打标或重发版本**。

```powershell
node scripts/release/release.cjs verify v1.2.3 --wait
node scripts/release/release.cjs sync-quark v1.2.3
```

若推送中断，先查 `git show --no-patch <标签>` 和 `git ls-remote --tags origin refs/tags/<标签>`。确认远端没有该标签、提交和公告仍是获准版本后，用 `git push --no-follow-tags origin refs/tags/<标签>` 只重推该标签。不要强制改写公开标签。

## 产物和测试

稳定标签使用 `v主.次.修订`，每段为 0 至 65535。SemVer 预发布或构建后缀会生成预发布。CI 在临时检出中同步两个 Cargo 工程、锁文件和 Windows 版本。不得在开发工作区直接执行 `prepare-release.cjs`。

本地运行 `./scripts/build/Build-HongHUD.ps1` 生成轻量 ZIP 与 SHA-256，加 `-Offline` 内嵌 WebView2。更换运行库时用独立解压的 CAB 复核[文件清单摘要](../scripts/release/Test-ReleasePayload.ps1)。默认取 Cargo 版本。旧版带 `-test-` 的 ZIP 仍支持下载，校验文件必须与 ZIP 同名配对。

```powershell
node --test test/integration/release-tag.test.cjs test/integration/release-sync.test.cjs test/integration/quark.test.cjs
```

## Microsoft Store

商店使用独立的 **Build Microsoft Store MSIX** 工作流。按 Partner Center 产品标识设置 `STORE_IDENTITY_NAME`、`STORE_PUBLISHER`、`STORE_PUBLISHER_DISPLAY_NAME`、`STORE_DISPLAY_NAME`。商店版本四段递增，末段为 0。提交前核对 `runFullTrust` 用途、隐私政策和商店签名流程。

本机预览需要 PowerShell 7.4+ 和 Windows SDK 的 MakeAppx.exe。

```powershell
./scripts/build/Build-HongHUD.ps1 -StageOnly
$stage = Get-Content dist/last-build.txt
./scripts/build/Build-StoreMsix.ps1 -Stage $stage -Preview
```
