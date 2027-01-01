# Windows 便携版更新

便携版默认通过 HTTPS 从 Oracle 获取[签名清单](https://updates.honghud.app/updates/latest.json)，使用内置 RSA 公钥验签。点击「更新并重启」后，客户端下载对应的 ZIP，核对文件大小和 SHA-256，通过后才解压并切换版本。商店版通过 Microsoft Store 更新。

客户端与发布核验共用[主源地址](../src/desktop/src/update/official-base.txt)。已发布的 v0.0.11 仍访问旧地址，且不跟随重定向。迁移期间需保留旧服务。

固定版本后停止启动检查。下载遇到断连或服务暂时不可用时，最多重试三次并续传。官方源可切换至同版本的 [GitHub Release](https://github.com/HongHUD/HongHUD-D4/releases)。限流时遵守等待时间或改用其他源。签名、包大小或摘要不符即停止。自建源不会回退到官方源。

## 版本切换

- [桌面端](../src/desktop/src/update.rs)按安装目录保存固定选择和备份，要求安装版本与用户确认的版本一致。[更新器](../src/desktop/src/update.ps1)核对包后才请求退出，等桌面释放数据锁再备份。新程序准备好后才提交启动指针。
- [数据备份](../src/desktop/src/update/profile.ps1)只收录本机设置、上次选择、攻略库、收藏、历史、备注和核心词条，排除联网统计设置、日志、诊断截图、运行会话和浏览器缓存。压缩包在本机应用数据目录的 `HongHUD-D4/updates/<安装目录摘要>/backups` 中，不随程序分发。
- 回退前验证上次程序文件，选择还原时再核对数据摘要和文件名。回退也会备份当前数据。保留原安装和上一版，[清理](../src/desktop/src/update/recovery.ps1)只处理已核验的更早版本。启动失败时恢复切换前的数据并尝试重启原程序。
- [交接与恢复](../src/desktop/src/update/transition.ps1)共用用户目录的切换锁。重启时先核对 `version-switch.pending` 与安装记录。启动指针已提交则保留新版，否则先为中断时的不同数据留存 `*.interrupted-*.zip`，再恢复切换前的备份。校验失败时保留记录并暂停打开资料，请勿直接删除标记或备份。
- 旧版本没有交接记录，第一次从旧版升级不会补建回退点。只有使用带备份功能的更新器切换后才可回退。
- 查看本机日志中的 `update_transfer` 可区分网络、限流、磁盘或验证问题。运行 `node --test test/desktop/update.test.cjs test/desktop/version-management.test.cjs` 测试续传、拒收、固定与回退，不需要正式密钥。

## 发布

仅从已合入主线的提交创建[带注释的版本标签](release-highlights.md)，注释正文用作发版公告。推送稳定版标签（例如 `v1.2.3`）后，先检查构建结果、标签指向和发布说明，再审批发布环境。手动构建仅生成测试产物。

公钥通过仓库变量 `UPDATE_PUBLIC_KEY` 注入客户端，私钥只通过受保护环境的 `UPDATE_PRIVATE_KEY` 提供给签名步骤。不要向仓库提交私钥或生产配置。轮换密钥时需要先用旧密钥签发过渡版本。

## 自建更新源

在构建时使用 `HONGHUD_UPDATE_BASE` 指定自己的 HTTPS 地址，例如 `https://updates.example.org/updates`，并配置独立的签名密钥。服务应支持以下只读路径。

| 相对路径 | 响应 |
| --- | --- |
| `latest.json` | 经签名的稳定版清单 |
| `packages/<sha256>.zip` | 对应的完整文件或单段 HTTP Range 响应 |

先验证签名、版本、大小与摘要，待 ZIP 就绪后再原子替换清单。原样转发签名清单。新版的 `schema=1` 在签名内增加可选的 `announcementBase64`（UTF-8 公告）和 `announcementDate`（UTC 签发日期）。旧客户端忽略这两项。整个清单上限为 32 KiB。

为清单和下载分别设置请求频率、并发与流量预算，限制进程资源，并配置用量告警。
