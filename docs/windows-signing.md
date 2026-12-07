# Windows 发布签名

v0.0.2 为未签名的 Windows 发行版，随 ZIP 提供 SHA-256 校验文件。以下流程适用于后续签名版本。

发布作业使用 DigiCert KeyLocker 为 `HongHUD-D4.exe` 和 `bin/HongHUD-Overlay.exe` 添加 Authenticode 签名和时间戳。Windows 验证两份签名、时间戳和签名证书的 SHA-256 指纹后，工作流才打包并计算 ZIP 的 SHA-256。任一检查失败都会阻止发布。

## 准备证书

1. 向 DigiCert 确认你的申请地区和身份类型可办理公开受信任的 Windows 代码签名证书。下单时选择 **KeyLocker 云端密钥托管**，确认支持无人值守的 SMCTL simple signing。标准代码签名证书即可。购买前确认审核后的发布者名称，这个名称会显示给 Windows 用户。[KeyLocker 签名说明](https://docs.digicert.com/en/digicert-keylocker/code-signing/sign-with-digicert-signing-tools/sign-binaries-with-smctl.html)
2. 完成身份审核和证书签发。在 DigiCert ONE 中记录服务地址、生产密钥别名和签名证书的 SHA-256 指纹。续期后要更新指纹。若拿到的是公开的 DER 格式 `.cer`，可用 `certutil -hashfile publisher.cer SHA256` 计算指纹。
3. 为 CI 配置有权使用这把密钥签名的身份，生成 API key 和用于客户端认证的 `.p12` 及其密码。代码签名私钥留在 KeyLocker。[DigiCert 的 GitHub Actions 凭据说明](https://github.com/digicert/code-signing-software-trust-action#readme)

## 配置 GitHub

打开仓库的 **Settings → Environments → windows-signing**，在该环境中填写下表。该环境允许 `main` 分支和 `v*` 标签。掌握发布标签创建权限的协作者应为可信发布人员；多人协作时可通过该环境的 Required reviewers 审核使用凭据的作业。[签名环境设置](https://github.com/HongHUD/HongHUD-D4/settings/environments)

| 类型 | 名称 | 值 |
| --- | --- | --- |
| Variable | `SM_HOST` | DigiCert 提供的生产服务 HTTPS 地址 |
| Variable | `SM_KEYPAIR_ALIAS` | 关联已签发证书的生产密钥别名 |
| Variable | `SM_CERT_SHA256` | 发布者签名证书的 SHA-256 指纹，64 个十六进制字符，可带冒号或空格 |
| Secret | `SM_API_KEY` | CI 身份的 DigiCert ONE API key |
| Secret | `SM_CLIENT_CERT_FILE_B64` | 客户端认证 `.p12` 文件内容的 Base64 |
| Secret | `SM_CLIENT_CERT_PASSWORD` | 客户端认证 `.p12` 的密码 |

已通过 GitHub CLI 登录并具有仓库管理权限时，可用以下 PowerShell 命令直接保存客户端证书。将示例路径换成本机的实际文件路径。

```powershell
[Convert]::ToBase64String([IO.File]::ReadAllBytes('C:\certs\digicert-client.p12')) |
    gh secret set SM_CLIENT_CERT_FILE_B64 --repo HongHUD/HongHUD-D4 --env windows-signing
```

## 首次验证与发布

1. 合并工作流后，打开 **Actions → Release HongHUD-D4 → Run workflow**，选择 `main`，版本可填 `v0.0.3-rc1`。手动运行会使用真实证书并生成 `signed-windows-x64` 工作流产物，仅推送版本标签才会发布 GitHub Release。
2. 下载 `signed-windows-x64`，解开外层产物包。用 `Get-FileHash .\HongHUD-D4-v0.0.3-rc1-test-windows-x64.zip` 对照同目录 `.sha256` 文件。再解开产品 ZIP，在产品目录运行以下命令。两个文件都应显示 `Valid`、预期发布者和时间戳机构。

   ```powershell
   Get-AuthenticodeSignature -LiteralPath '.\HongHUD-D4.exe', '.\bin\HongHUD-Overlay.exe' |
       Select-Object Path, Status, @{n='Publisher';e={$_.SignerCertificate.Subject}},
           @{n='TimeStamper';e={$_.TimeStamperCertificate.Subject}}
   ```

3. 验证通过后，在包含本工作流且已合入 `main` 的提交上创建并推送新的版本标签（例如 `v0.0.3`）。签名成功后 Release 将附带签过名的压缩包内容和对应校验文件。

如果报 `Configure SM_…`，检查变量或 secret 的名称、类型以及所属环境。认证失败时检查客户端证书、密码、API key 和密钥使用权限。证书指纹不符时，请从 DigiCert 核对当前发布证书。Windows 显示经过验证的发布者后，新程序仍可能在积累足够信誉前触发 SmartScreen 提示。[微软 SmartScreen 说明](https://learn.microsoft.com/en-us/windows/apps/package-and-deploy/smartscreen-reputation)
