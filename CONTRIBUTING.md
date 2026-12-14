# 参与 HongHUD-D4

可以从修正文档、补充回归测试或修复一个可复现的问题开始。较大的功能和架构改动建议先开 Issue 讨论范围。涉及未公开的安全问题时，请勿在公开 Issue 或 PR 中贴出凭据、敏感日志或可被滥用的细节。

## 从 Fork 提交第一个 PR

1. 登录 GitHub，打开 [HongHUD-D4](https://github.com/HongHUD/HongHUD-D4)，点击 **Fork** 创建个人副本。无需组织邀请、上游写权限或任何发布密钥。
2. 在 PowerShell 中将下面的用户名替换为自己的 GitHub 用户名。首次克隆时运行以下命令。

   ```powershell
   git clone https://github.com/YOUR_USERNAME/HongHUD-D4.git
   cd HongHUD-D4
   git remote add upstream https://github.com/HongHUD/HongHUD-D4.git
   ```

3. 每次开始新改动前，确认工作区干净，从上游主线创建分支。示例中的 `origin` 指个人副本，`upstream` 指本仓库。

   ```powershell
   git status --short
   git fetch upstream
   git switch --no-track -c fix/tooltip-position upstream/main
   ```

4. 完成改动和验证后，按需暂存文件，检查差异并推送到个人副本。

   ```powershell
   git add -p
   # 新文件请用 git add -- 文件路径 单独添加
   git diff --cached --check
   git diff --cached
   git commit -m "修正窗口模式下的提示框位置"
   git push -u origin HEAD
   ```

5. 在 GitHub 点击 **Compare & pull request**，确认目标为 `HongHUD/HongHUD-D4:main`。一个 PR 聚焦一个问题。按模板填写验证结果和贡献许可确认。继续修改时推送到同一分支即可。

## 如何验证

文档改动请检查链接、命令和预览。代码改动请在 Windows x64 上使用 Node.js 22 或更新的 LTS、稳定版 Rust 和 Windows 资源编译器。MSVC 用户可在安装了 Windows SDK 的开发者 PowerShell 中运行。完整打包步骤见 [README](README.md#构建与复测)。

在仓库根目录按改动范围运行以下检查。桌面更新测试还需要 PowerShell 7 和 Windows PowerShell。

```powershell
$tests = Get-ChildItem desktop_native/tests/*.test.cjs,scripts/*.test.cjs,.github/cla/*.test.cjs
node --test $tests.FullName
cargo test --locked --manifest-path desktop_native/Cargo.toml
cargo check --locked --tests --manifest-path overlay_native/Cargo.toml
cargo test --locked --manifest-path overlay_native/Cargo.toml --bin HongHUD-Overlay -- matcher::tests
```

涉及识别时，请补充能复现问题的样本或测试，说明分辨率、缩放、窗口模式和预期高亮位置。截图仅保留必要区域，遮盖角色名、聊天和账号信息。请勿提交完整诊断日志、用户配置、密钥、安装包或构建目录。无法运行的测试请注明原因。

## 审查与发布

- 正式 PR 由 @hongge-ai 负责审查。草稿可用于讨论。每次新增提交后重新检查最新差异，等待负责人明确同意该版本，再由维护者使用 **Squash and merge**。不得直接推送主线或启用自动合并。
- 自动检查覆盖桌面测试、悬浮层编译与匹配测试，以及新增依赖的已知漏洞。实机画面和完整 OCR 验证仍需单独进行。检查通过不代表已获合并许可。
- 外部 PR 可能需要维护者先批准运行工作流。批准前应检查工作流、构建脚本、依赖和测试的改动。请勿在有生产凭据的机器上运行不受信任的代码。
- 构建与测试使用 GitHub 托管的临时运行器和只读仓库权限。独立的 CLA 工作流从主线读取脚本及协议，只通过 GitHub API 核对身份、评论、发布回执和提交状态。不得引入生产环境、签名密钥、自托管运行器或发布操作，也不得在高权限工作流中执行外部 PR 代码。

## 贡献许可

提交前请阅读 [CLA](CLA.md)、[LICENSE](LICENSE) 和 [第三方声明](NOTICE.md)。**你保留著作权，并单独授予项目原作者全球、免费、免版税的商业使用、闭源发行、再许可及转让许可等权利。** 公众仍按 PolyForm Noncommercial License 1.0.0 使用项目。第三方代码、图像、模型和数据请注明来源、适用许可及必要的署名信息。授权不明确时请先讨论，暂不上传。

### 如何确认 CLA

1. 使用与 GitHub 账号关联的提交邮箱，正确标记共同作者。发起 PR 后，除原作者本人外，提交人及所有作者都需分别确认。
2. 在 PR 的 **Conversation** 中找到 GitHub Actions 的“需要确认贡献许可”提示，核对协议链接、PR 编号和当前提交。接受协议时，用本人账号将提示框内的整行文字单独发为新评论。不要添加引号、代码围栏或个人证件信息。勾选模板、审批代码或他人代签均无效。
3. 查看 `HongHUD / CLA` 提交状态和确认回执。推送新提交、变基、协议摘要变化时须重新确认。评论被编辑或删除后请重新发出确认。企业、职务或受托创作需另行核验权属及书面授权。

### 维护者核验

- 合并前确认回执中的 PR 编号、提交 SHA、协议版本及 SHA-256 与当前版本相符，逐一核对真实作者及第三方授权。GitHub 账号和提交元数据不能单独证明真实身份或权属。原作者以固定 ID 识别，无需向自己授权。
- 单个 PR 超过 100 个提交、任一提交超过 10 位作者、账号无法关联或 API 返回不完整时，检查会报错。请拆分 PR 或修正作者信息，保留所有实际作者。不要将未识别的账号当作已签署。
- 在 **Actions → Contributor agreement** 选择主线并输入 PR 编号可手动复核。协议变化后须对所有未合并 PR 重新运行。合并前下载该次工作流的 `cla-*` 存档，将协议和 JSON 回执另存至访问受限的长期档案。工作流产物有保留期限，缺少回执或存档失败时请先排查。
- 工作流进入默认分支后，使用测试 PR 验证签署前后状态及重新提交后的失效行为，再在主线规则中将 `HongHUD / CLA`（来源 GitHub Actions）设为必需状态。启用前不能依赖 GitHub 自动阻止合并。即使检查通过，仍须负责人明确同意。
