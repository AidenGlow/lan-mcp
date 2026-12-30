#requires -Version 7.0
# 在构建完成后运行。只核对现有签名及错误处理，不签发证书，也不请求真实签名。
$ErrorActionPreference='Stop'
$PSNativeCommandUseErrorActionPreference=$true
$rust=(Resolve-Path -LiteralPath "$PSScriptRoot/..").Path
$project=(Resolve-Path -LiteralPath "$rust/..").Path
$exe=Join-Path $project 'dist/远控MCP-Rust.exe'
$original=(Get-FileHash -LiteralPath $exe -Algorithm SHA256).Hash
$version=(Get-Item -LiteralPath $exe).VersionInfo.ProductVersion
$destination=Join-Path $project "dist/signed-$version"
$prior=Test-Path -LiteralPath $destination
$temp=Join-Path $project 'build/rust/tmp'
$before=@(Get-ChildItem -LiteralPath $temp -Filter 'signing-*' -Directory | Select-Object -ExpandProperty Name)
. "$rust/signing.ps1"

function Assert-LanMcpRejection([scriptblock]$Action,[string]$Expected) {
    try { & $Action | Out-Null } catch {
        if (!$_.Exception.Message.Contains($Expected)) { throw }
        return
    }
    throw "本应拒绝操作，预期包含 $Expected"
}

$check=& "$rust/bundle.ps1" -CheckSigning
if (!$check.SignTool -or @($check.Certificates).Count -ne $check.CertificateCount) {throw '证书预检结果不完整。'}
$tool=$check.SignTool
$known=Get-AuthenticodeSignature -LiteralPath $tool
$thumb=$known.SignerCertificate.Thumbprint
$absent='0'*40
if ($check.Certificates.Thumbprint -contains $absent) {throw '测试编号已被占用，停止测试。'}
Assert-LanMcpSignature -File $tool -Thumbprint $thumb -Tool $tool
'Windows SDK 样本的 Authenticode 签名、证书和时间戳验证通过。'
Assert-LanMcpRejection { Assert-LanMcpSignature -File $tool -Thumbprint $absent -Tool $tool } '签名证书不匹配'
Assert-LanMcpRejection { Assert-LanMcpSignature -File $exe -Thumbprint $thumb -Tool $tool } '文件签名无效'
Assert-LanMcpRejection { Resolve-LanMcpSigningCertificate -Thumbprint $absent -Store CurrentUser } '找不到指定的有效代码签名证书'
Assert-LanMcpRejection { Resolve-LanMcpSigningCertificate -Thumbprint $absent -Store LocalMachine } '找不到指定的有效代码签名证书'
if ($prior) {
    Assert-LanMcpRejection { & "$rust/bundle.ps1" -Sign -Thumbprint $absent } '同版本签名目录已存在'
} else {
    Assert-LanMcpRejection { & "$rust/bundle.ps1" -Sign -Thumbprint $absent } '找不到指定的有效代码签名证书'
}
$after=@(Get-ChildItem -LiteralPath $temp -Filter 'signing-*' -Directory | Select-Object -ExpandProperty Name)
if (@($after | Where-Object {$_ -notin $before}).Count -ne 0 -or (Test-Path -LiteralPath $destination) -ne $prior -or
    (Get-FileHash -LiteralPath $exe -Algorithm SHA256).Hash -ne $original) {
    throw '签名失败后残留临时目录、错误发布或原始文件变化。'
}
'错配证书、未签名程序和不存在的证书均被拒绝。原 EXE、发布目录和临时目录检查通过。'
