# Windows 便携版更新

稳定版客户端读取 `https://brotherhong.com/updates/latest.json`。腾讯云硅谷轻量服务器在现有 HTTPS 站点提供服务。玩家点「更新并重启」后，客户端验证 RSA 公钥签名，按 SHA-256 定位 ZIP，以 HTTP Range 续传。大小和哈希通过后才解压，在新面板启动成功后切换默认启动目录。配装保存在原用户目录。商店安装版沿用商店发布流程。

## 发布与同步

在 GitHub 的 repository variables 中设置 `UPDATE_PUBLIC_KEY`（RSA 公钥 XML）。环境 `server-updates` 的 secret `UPDATE_PRIVATE_KEY` 保存同一对密钥的私钥，仅允许受信任的 `v*` 标签部署。首次生成的私钥另存于配置电脑的 Windows 用户级 DPAPI 备份，位于 `%LOCALAPPDATA%/HongHUD-release-keys/stable-origin-v1.dpapi`，应另行安排安全备份。更换密钥前先用旧密钥发布过渡客户端。

将改动合入 main 后推送新稳定标签，例如 `vX.Y.Z`，现有 Actions 将轻量 ZIP、校验文件和签名清单发布在同一 Release。预发布标签没有稳定版清单。服务器每五分钟主动检查最新 Release，仅导入签名有效且版本递增的包。下载和验证完成后先原子替换包，再切换清单。同步失败会继续提供旧版。首次部署使用已发布的 v0.0.3 官方 ZIP 初始化；该版本的用户要手动安装一次带更新入口的新版本。

可用 `systemctl status honghud-origin honghud-sync.timer` 查看状态，`journalctl -u honghud-sync` 查看同步记录。Public endpoint 和本地发布脚本可在测试环境分别通过 `HONGHUD_UPDATE_BASE`、`HONGHUD_VERSION` 覆盖。轻量包以外的历史文件不会自动删除，定期检查磁盘空间。

## 正式下载的流量保护

- Nginx 只允许 GET 和 HEAD，按可信代理还原的客户端 IP 限流。每 IP 2 请求/秒，突发 8，最多 3 个并发。全站更新路径最多 30 请求/秒，突发 48，共 24 个并发，每连接限速 1 MiB/s。
- ZIP 正文按请求的字节区间提前扣减 SQLite 配额。每 IP 每个 UTC 自然日 512 MiB，所有人每天 12 GiB、每个 UTC 自然月 300 GiB。超过任意一项返回 HTTP 429。中途取消仍计入已预留的区间，断点续传仅为后续区间另行预留。
- 全局额度仅覆盖 ZIP 正文。清单、响应头、其他网站流量和云商的实例流量计费周期分别计算。下载源通过本机 Unix socket 对接 Nginx，站点的位置规则禁用响应缓存，未开放上传接口。
- 额度变更见 `scripts/update-origin/origin.py`，频率和并发见同目录的两个 Nginx 配置。SQLite 库在 `/var/lib/honghud-quota`，保留它可在进程重启时继续累计。服务文件、Nginx 配置模板、同步脚本和配额测试都在 `scripts/update-origin/`。
