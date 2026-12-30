# Windows EXE 发布签名

[v2.0.0-alpha.13](https://github.com/AidenGlow/lan-mcp/releases/tag/v2.0.0-alpha.13) 发布的 EXE 没有数字签名。该版本的 [MIT 许可证](../../LICENSE) 同时以 [LICENSE.txt](https://github.com/AidenGlow/lan-mcp/releases/download/v2.0.0-alpha.13/LICENSE.txt) 随 Release 提供。下载后可以核对发布页的 SHA-256，文件摘要只用于比对内容。

## 检查手上的 EXE

用 PowerShell 7 在下载目录运行。若使用 ZIP 中的文件，将文件名换成 `远控MCP-Rust.exe`。

```powershell
$signature = Get-AuthenticodeSignature -LiteralPath ".\lan-mcp.exe"
$signature | Select-Object Status, SignatureType, SignerCertificate, TimeStamperCertificate
Get-FileHash -LiteralPath ".\lan-mcp.exe" -Algorithm SHA256
```

`NotSigned` 代表未签名。`Valid` 表示当前 Windows 环境的签名验证通过。仍需核对发布者身份。组织内部信任的证书在其他设备上可能不受信任。[微软的代码签名说明](https://learn.microsoft.com/zh-cn/windows/apps/package-and-deploy/code-signing-options)介绍了公开发行和内部测试的区别。

## 发布者预检

构建使用 Windows SDK 里的 x64 [SignTool](https://learn.microsoft.com/zh-cn/windows/win32/seccrypto/signtool)。在源码仓库的 `rust` 目录中先运行下列只读命令。

```powershell
$check = .\bundle.ps1 -CheckSigning
$check | Select-Object SignTool, CertificateCount
$check.Certificates | Format-Table Store, Thumbprint, Expires
```

预检检查签名工具的微软签名，并查找当前用户或计算机个人证书库中处于有效期、具备代码签名用途及关联私钥的非自签候选。只列出证书库、公开指纹和有效期。候选数量为零时请先准备代码签名凭据。组织或硬件令牌提供的证书需先通过其提供程序在 Windows 证书库中可用。

脚本不创建、导出或上传私钥，不修改信任根。请勿把证书私钥、密码、令牌或凭据文件放入仓库。符合条件的开源项目也可了解 [SignPath Foundation](https://signpath.org/terms) 的独立审核与托管签名服务，当前脚本只支持 Windows 证书库。

## 生成签名版

先完成构建和本地检查。核对证书持有者及用途，从预检结果取出对应的 40 位指纹。根据证书所在位置指定 `CurrentUser` 或 `LocalMachine`。

```powershell
.\build.ps1 -Test
.\tests\signing.ps1
$thumbprint = Read-Host "输入已核对的代码签名证书指纹"
.\bundle.ps1 -Sign -Store CurrentUser -Thumbprint $thumbprint
```

- 脚本先核对构建产物和发布文件，验证证书链与吊销状态。硬件令牌可能要求持有人在本机确认。
- SignTool 用指纹选择证书，用 SHA-256 对副本签名，并向 [DigiCert RFC 3161 时间戳服务](https://knowledge.digicert.com/general-information/rfc3161-compliant-time-stamp-authority-server)请求 SHA-256 时间戳。证书链检查和时间戳请求需要网络。
- 脚本检查 Authenticode 状态、签名者指纹和时间戳，再调用 `signtool verify /pa /all /tw`。若任何步骤失败，签名包不会发布，也不会自动改用未签名程序。
- 成功后在本地 `dist/signed-版本号/` 生成 `lan-mcp.exe`、`lan-mcp-windows-x64.zip`、`LICENSE.txt` 和 `SHA256SUMS.txt`。压缩包中的程序与签名 EXE 逐字节相同。签名会改变文件摘要，请使用这次生成的校验表。
- 该命令不会上传文件、覆盖同版本的签名目录或修改已有 Release。单独运行 `.\bundle.ps1` 仅生成普通试用包。

## 测试范围

`tests/signing.ps1` 使用 Windows SDK 已签名样本检查验签流程，另测证书错配、未签名文件、缺失证书与失败清理。测试不调用真实私钥。新签名版本发布前还应在独立的 Windows 环境验证发布者、时间戳和 SHA-256。
