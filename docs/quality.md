# 本地日志与联网质量统计

| 功能 | 默认行为 | 入口 |
| --- | --- | --- |
| 本地诊断 | 开启，5 MB，已保存的选择优先。F7 诊断包另存，均不自动上传 | [设置](../src/shared/diagnostics/settings.rs)、[批量写入](../src/shared/diagnostics/log.rs) |
| 联网质量统计 | 无服务或未同意时不发送。只有桌面端可以发送 | [同意与汇总](../src/desktop/src/quality.rs)、[接收端](../src/telemetry/worker.mjs) |

## 排查日志

旧设置 `perf_telemetry` 只控制本地日志。`D4_PERF_LOG` 可指定日志位置，显式关闭优先。独立运行悬浮层的性能测试仍按该变量启用。

两端共用 `diagnostics.jsonl`。后台按 5 秒或 64 KiB 合并写入，正常退出会请求刷新。空批次不写。轮转时保留最近约四分之三的完整行。按 `unix_ms` 排序查看事件，`suppressed` 是同类事件被限频的次数。性能样本用 `window_ms` 和 `dropped` 标明窗口和丢弃数。

## 接收服务

仅在正式接入获准后配置。先确认处理主体、地区、接收方联系方式、跨境告知和适用的评估及同意义务。数据库地域无法限制全部边缘处理，[请求日志可能保留 IP](https://developers.cloudflare.com/workers/observability/logs/workers-logs/)。独立限额，避免耗尽[官网共享配额](https://developers.cloudflare.com/pages/functions/pricing/)。[中国网络](https://developers.cloudflare.com/china-network/)另有订阅和备案条件。

1. 先离线运行 `node --test test/integration/quality.test.cjs test/desktop/diagnostics.test.cjs`，Node 24 可覆盖 SQLite。核对接收端拒绝未知字段、超长请求、非正式版本和限流。只用无玩家数据的测试请求验证各运营商的连通性，未测地区保留未知。
2. 在独立 D1 建库时选择地域，应用[表结构](../src/telemetry/schema.sql)。将 [Worker 配置示例](../src/telemetry/wrangler.example.jsonc)复制到本机 `.local/`，按配置所在目录修正 `main` 路径，设置数据库绑定、独立限流与自定义 HTTPS 域名。关闭请求日志，确认备份保留期。空的 `ALLOWED_RELEASES` 拒绝全部报告，允许的稳定标签用逗号分隔。
3. 便携版稳定标签工作流可读公开变量 `QUALITY_NOTICE`。它是包含 `host`、`recipient`、`region`、`privacy`、`revision` 和 `channel` 的 JSON。填写纯域名、接收方、实际处理地区、HTTPS 隐私说明网址、告知版本及 `portable`。不得放入密钥。服务接收路径固定为 `/v1/quality`。未配置时不弹窗，不联网统计。变更告知须重新同意，已拒绝者不重复询问。
4. 确认首次拒绝、撤回、设置损坏和升级时不会补发。桌面约每小时和退出时按需尝试一次，失败不重放。悬浮层只通过当前会话传计数，每分钟更新一次。退出时核对最后一份有效状态。离线回退不计入联网更新结果。更换会话去重，不发送会话编号、授权标识、攻略、图片、OCR 文本或日志。

撤回时先停发并清空待发计数。若无法更新 `settings.json`，助手会尝试在同目录创建空文件 `settings.quality-off`，重启后仍优先停发。只有重新明确同意才会移除标记。若整个目录不可写，本次运行保持停发，重启前需恢复写入权限并重新选择「不参与」。已发出的请求无法撤回。

## 查看结果

经授权从 D1 执行 `SELECT * FROM report`，将 JSON 结果交给 `node scripts/maintenance/quality-report.cjs <结果文件>`。报表只看最近 30 个 UTC 日，写入新日期时清理旧行。停用服务时另行清理数据库和备份。

按版本与渠道比较送达样本。在线导入统计有效请求的终态，部分结果也算读取成功，跳过缓存、文章和取消。捕获区分新帧、无变化、无效帧和错误。装备 OCR 排除取消与缓存复用，成功耗时分为小于 50、50 至 149、至少 150 毫秒。失败率反映任务执行结果，不能衡量识别准确率、全量崩溃率或独立用户数。公开入口可能漏报或收到伪造计数。
