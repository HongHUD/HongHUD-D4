# Phase 8 · Windows x64 便携包核对

以 `f08d72e` 的受版本控制文件在独立目录构建，使用 Rust 1.99.0、`x86_64-pc-windows-gnu`、PowerShell 7.7 和锁定依赖。按手动构建流程写入测试版本 `v0.0.8-phase8.1`，标记为 `stable=false`。两个候选包都未配置在线更新、未签发、未上传。其 SHA-256 仅标识这一次的本机产物，重建时以实际文件和随包校验文件为准。

| 候选 ZIP | 文件数 | 字节 | SHA-256 |
| --- | ---: | ---: | --- |
| 轻量 | 53 | 81,334,468 | `9F43A2AA9A7F9AD7F738D3EDF4400C4A0E1ACF9B0AFA013BC05BE4555BF1E790` |
| 离线 | 311 | 537,166,162 | `7A1EB951E6A81C856E54D9FC7330B399B979F8E27FB2B39005E9D18453F3776F` |

无游戏待机测试选用上表轻量包。重启握手测试会启动同名的临时桌面程序，须与待机测试分开运行，以免触发待机脚本的进程保护。

## 文件与来源

- 检查两个实际 ZIP 的文件名、长度、CRC-32、SHA-256 与校验文件。53 个共同文件与轻量暂存目录逐一相符。离线包多出的 258 个文件全部匹配另行展开的 WebView2 158.0.4370.61 x64 CAB。构建脚本核对 CAB 和 ONNX Runtime 1.32.0 NuGet 包的固定摘要。另将两个运行库 DLL 和两份许可文件比回 NuGet 包，将 WebView2Loader.dll 比回锁定依赖，核对四份系统 VC 运行库的内容和 Authenticode 签名。
- 两个 EXE 均为 x64，文件及产品版本均为 `0.0.8-phase8.1`，与各自的 release 编译输出一致。桌面程序逐字节找到 22 个内嵌输入，包含网页目录 12 个文件、两个品牌图和八份目录及资源。面板资源检查确认客户端 3.3.1.74542 对应 1,944 个条目、1,525 份独立内容。两个地图索引及原始地形文件、29 个技能图标、OCR 模型和字典随包核对。
- [发布清单检查](../scripts/release/Test-ReleasePayload.ps1)及[反例测试](../test/integration/Test-ReleasePayload.ps1)通过。另扫描两个 EXE、网页目录、两份解压后的导入数据、随包说明及启动脚本等，未命中本次检查的工作区、用户路径、测试目录或[回归清单](../test/baselines/mercenary-11.json)中 10 个攻略标识。未发现额外缓存、日志、测试或调试文件。
- 使用轻量包暂存的 ONNX Runtime 和 OCR 资源执行[发布检查](../test/overlay/Test-ReleaseChecks.ps1)。核对[六份原图记录](../test/overlay/release-originals.json)后，12 项原图用例和 1 项包内 OCR 用例通过，重复引用不增加来源数。原脚本执行的 5 项旧时钟及 5 项巅峰推演未计入验收。按[本次更新的清单](phase8-validation.md#历史用例)重新执行 Debug 与 Release，各通过 314 项逻辑与资源检查、12 项原图检查及包内 OCR，排除 235 项待补输入。

## 双端启动与退出

将已核验的两份 ZIP 各自解压到新目录，用[隔离启动检查](../test/integration/Test-PortableStartup.ps1)分别运行包内桌面程序。两次均通过独立的临时配置加载同一份已核实的完整选择，核对原始来源、区分大小写的攻略标识、修订及变体，收到 12 张同修订的目标卡。轻量版使用系统 WebView2，离线版使用解压目录的固定运行库。两次均由桌面端拉起对应悬浮层，状态为等待游戏。正常关闭后双端退出码均为 0，无诊断警告或错误。第一次试跑未在父进程退出前保留子进程句柄，无法取得退出码，修正检查器后重新跑完两种包。

本机已有 WebView2。没有切断系统网络，也没有在玩家原配置目录执行升级。[重跑命令与无游戏待机数据](phase8-validation.md#复跑方法)单列。

## 更新与回退

[本地更新测试](../test/desktop/update.test.cjs)以一次性密钥和回环服务核对签名清单，拒绝改写载荷。中断后分别核对 HTTP 206 续传和服务端返回 200 时重新下载。另在 Windows PowerShell 5.1 中调用产品更新脚本的 `Download`，使用轻量 ZIP 的完整缓存副本，核对大小和摘要。将副本改动一字节后拒绝并清除错误缓存。原 ZIP 未动。

[重启握手测试](../test/desktop/update-restart.ps1)使用临时小程序和隔离目录。连续两次切换成功，第三次启动失败时保留原活动指针并重新启动旧程序。此项替代了清单和下载步骤。生产签名、真实 HTTPS 源、正式程序的跨版本更新、实际离线机器上的首次启动和 GitHub Actions 的 MSVC 构建仍需单独验证。

## 复跑

在新的 Windows x64 PowerShell 7 会话中，从仓库根目录运行。需要 Git、Node 24、Rust 和 Windows 资源编译工具。先按仓库规则执行 `git fetch origin`。下方的本地克隆以外层仓库为远端，显式取其 `refs/remotes/origin/main` 快照，分离检出本次核对的提交。版本准备脚本在副本内检查该提交的主线归属，外层仓库可以停在功能分支。换行设置仅在副本生效，与本次构建输入一致。依赖归档可预先放入新建的 `$cache`，或由构建脚本下载并核对固定摘要。

```powershell
$ErrorActionPreference = 'Stop'
$repo = (Get-Location).Path
$work = (New-Item -ItemType Directory -Path (Join-Path $repo ('.local/phase8/release/' + [guid]::NewGuid().ToString('N').Substring(0,12)))).FullName
$src = Join-Path $work 'src'
$cache = (New-Item -ItemType Directory -Path "$work/cache").FullName
$runtime = (New-Item -ItemType Directory -Path "$work/runtime").FullName
$env:TEMP = $env:TMP = (New-Item -ItemType Directory -Path "$work/tmp").FullName
$env:CARGO_TARGET_DIR = $null
$env:HONGHUD_UPDATE_BASE = $env:HONGHUD_UPDATE_PUBLIC_KEY = ''
$env:GITHUB_EVENT_NAME = 'workflow_dispatch'
$env:GITHUB_OUTPUT = "$work/versions.txt"
$env:MANUAL_VERSION = 'v0.0.8-phase8.1'
$commit = 'f08d72edf7bab6ba6e2e513279deaeec9b04b919'
git clone --local --no-hardlinks --no-checkout --no-tags -c core.autocrlf=true -- $repo $src
if ($LASTEXITCODE) { throw 'clone' }
git -C $src fetch origin --no-tags '+refs/remotes/origin/main:refs/remotes/origin/main'
if ($LASTEXITCODE) { throw 'origin/main snapshot' }
git -C $src switch --detach $commit
if ($LASTEXITCODE -or (git -C $src rev-parse HEAD) -cne $commit) { throw 'checkout' }
Push-Location $src
try {
    node scripts/release/prepare-release.cjs
    if ($LASTEXITCODE) { throw 'version' }
    ./scripts/build/Build-HongHUD.ps1 -Version $env:MANUAL_VERSION -Cache $cache
    $light = Get-Content dist/last-build.txt -Raw
    ./scripts/build/Build-HongHUD.ps1 -Version $env:MANUAL_VERSION -Cache $cache -Offline
    expand.exe '-F:*' "$cache/webview-fixed.cab" $runtime | Out-Null
    if ($LASTEXITCODE) { throw 'expand' }
    $fixed = (Get-ChildItem -LiteralPath $runtime -Directory).FullName
    & "$repo/test/integration/Test-Phase8Release.ps1" -Source $src -Version $env:MANUAL_VERSION -LightStage $light -Runtime $fixed -Cache $cache
    node scripts/assets/panel-assets.mjs --check
    if ($LASTEXITCODE) { throw 'assets' }
    ./test/integration/Test-ReleasePayload.ps1
    node --test test/desktop/update.test.cjs test/integration/panel-assets.test.cjs test/integration/release-tag.test.cjs
    if ($LASTEXITCODE) { throw 'node' }
} finally { Pop-Location }
```

[双包比对脚本](../test/integration/Test-Phase8Release.ps1)核对 ZIP 校验文件、逐项长度、CRC-32、SHA-256、依赖来源、两端程序与版本、内嵌输入和独立展开的运行库。包内 OCR 按[发布检查说明](../test/README.md#悬浮层发布检查)单独复跑，只统计来源核实且符合本轮口径的项目。

另在临时外层仓库停留于非主线提交时复核克隆和版本准备，内层副本仍检出指定提交。版本准备完成后，349 个构建输入与本次构建相符。对两份 ZIP 的副本改错 CRC，并重新生成压缩包的 SHA-256 校验文件，比对仍能拒绝异常副本。此反例及前述缓存损坏检查不改原包。

待机测试结束后，在同一会话里单独检查重启握手。

```powershell
powershell.exe -NoProfile -NonInteractive -ExecutionPolicy RemoteSigned -File "$src/test/desktop/update-restart.ps1"
if ($LASTEXITCODE) { throw 'restart' }
```
