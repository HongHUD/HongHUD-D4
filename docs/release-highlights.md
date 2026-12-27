# 用带注释的 Tag 发布 Windows 便携版

版本号取自 Tag 名，面向玩家的公告取自同一个 Tag 的完整注释。每次发版只推送一个 Tag，无需提交版本号或修改本文。商店 MSIX 继续使用独立的构建流程。

## 先试构建

在 GitHub Actions 中选择「Release HongHUD-D4」，从 main 手动运行，输入计划使用的版本号。手动运行只生成测试包，不创建 Tag、签名更新清单或发布 Release。下载并解压 `unsigned-windows-x64` 后检查程序版本、启动和更新流程。

## 悬浮层检查

试构建与正式发布共用[悬浮层测试清单](../test/README.md#悬浮层发布检查)。检查从编译出的测试程序读取用例列表，核实原图来源、记录的客户区和文件摘要，使用打包的 ONNX Runtime 读取装备原图。新增用例未分类、原图变更或任一必测断言失败时停止构建。

Actions 摘要会把待补画面证据的用例单列，日志保留具体名称。复核这些缺口和对应玩家影响后再决定发布。历史失败的处理进度单独记录，发布检查通过不能代替实机验收。

## Windows 下载文件名

轻量版统一使用 `HongHUD-D4-<Tag>-windows-x64.zip`，离线版在扩展名前加 `-offline`。校验文件名为 ZIP 全名加 `.sha256`，正文中的文件名也要一致。预发布状态由 Tag 和 GitHub Release 标识。手动试构建沿用相同文件名，只保存在 Actions 的产物中。

首次切换前确认官网、更新服务和[夸克同步工具](quark-release.md)都能读取新旧命名。保留历史 Release 的文件及校验文件，避免旧链接失效。

## 确认发布后推送 Tag

先在本机 `.local/release-notes.md` 写好 UTF-8 Markdown 公告。首行可以直接写标题，正文列出玩家能看到的变化、使用方式及兼容性提醒。公告会公开显示，请勿写入个人信息、调试记录或密钥。

以下 PowerShell 示例使用 `v1.2.3`。替换为本次版本，确认提交与验收过的版本一致后，再执行打标和推送命令。

```powershell
git fetch origin
git log -1 --oneline origin/main
$tag = 'v1.2.3'
git tag -a $tag origin/main --cleanup=verbatim -F .local/release-notes.md
git show --no-patch $tag
```

`--cleanup=verbatim` 保留以 `#` 开头的 Markdown 标题。检查 Tag 指向和公告无误后，只推送本次标签。

```powershell
git push origin "refs/tags/$tag"
```

## CI 校验与发布

- Tag 必须带非空注释，且直接指向已合入 `origin/main` 的提交。支持带签名的 Tag，签名块不写入公告。构建或审批期间若 Tag 发生变动，发布任务会停止。
- 稳定版使用 `v主版本.次版本.修订号`，三个数字均在 0 到 65535 之间。带 SemVer 预发布后缀或构建信息的版本（例如 `v1.2.3-rc.1`）标记为预发布，不生成稳定更新清单。
- CI 只在临时工作区同步两个 Cargo 包及锁文件中的本项目版本和 Windows 版本资源。Cargo 和文件版本字符串去掉开头的 `v`，Windows 数字版本使用四段数字，末段为 0。应用内显示版本和 ZIP 文件名保留完整 Tag。
- 构建和测试完成后，按 [Windows 便携版更新](server-updates.md) 检查产物和审批发布环境。稳定版沿用签名清单和原有密钥配置。GitHub Release 保留安装说明、英文摘要和自动变更记录。公告不会放入玩家 ZIP。

## 本地检查

在仓库根目录运行 `node --test test/integration/release-tag.test.cjs`。测试使用临时 Git 仓库，不向远端写入 Tag。不要在开发工作区直接运行 `scripts/release/prepare-release.cjs`，该脚本会改写构建输入。
