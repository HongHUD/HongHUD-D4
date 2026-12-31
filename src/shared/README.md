# 双端共享源码

src/desktop 与 src/overlay 分别保留 Cargo.toml、锁文件和二进制入口。两个 main.rs 通过 Rust 模块路径包含这里的源码。改动后需要验证两端测试和构建。

| 位置 | 职责 |
| --- | --- |
| build_data/ | 游戏配装、职业机制、佣兵、消耗品和装备数据。优先沿用客户端字段、ID 和层级，平台特有转换留在导入端 |
| catalog.json | 导入、图标打包、配装识别共用目录 |
| [session.rs](session.rs) | `Selection`、`AffixStyle`、`Status`、`Snapshot`、会话目录锁和文件名。桌面发送借用的 JSON，悬浮层读成 `BuildData`。状态按启动实例、修订和攻略标识筛选 |
| [session_job.rs](session_job.rs) | 桌面启动的悬浮层在读取选择前加入专属 Windows Job。桌面和独立回放分别独占自己的会话目录，见[会话隔离](../../docs/runtime-reliability.md) |
| boss_notice.rs、overlay_states.rs | 双端通知和状态协议。桌面 src/overlay_states.rs 将协议转成面板脚本 |
| diagnostics/、hellwyrm_data.rs | 诊断设置、日志、地图数据 |
| ../build-support/windows_brand.rs | 两端 build.rs 使用的 Windows 资源编译逻辑 |

会话中的攻略和方案由用户选择，职业来自攻略。状态只回传当前选择、显隐、命中和问题，不包含玩家职业或选角信息。选角和断线会清空上次命中，攻略选择不变。

共享模块不依赖任一端的私有源码。业务决策留在各端，[工程地图](../../docs/ARCHITECTURE.md)列出各端职责。测试样例仅在测试目标中从 `test/` 引入。共享字段变化后用 `./scripts/dev/Test-HongHUD.ps1` 构建并测试两个锁定工程，按[验证入口](../../test/README.md)选择额外回放。
