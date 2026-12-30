#requires -Version 7.0
# 只使用 Windows 证书库及 SDK。签名密钥由证书提供程序管理。
function Get-LanMcpSignTool {
    $kits=(Get-ItemProperty -LiteralPath 'HKLM:\SOFTWARE\Microsoft\Windows Kits\Installed Roots' -Name KitsRoot10).KitsRoot10
    $sdk=Get-ChildItem -LiteralPath (Join-Path $kits 'bin') -Directory |
        Where-Object { $_.Name -match '^10\.\d+\.\d+\.\d+$' -and (Test-Path -LiteralPath "$($_.FullName)/x64/signtool.exe" -PathType Leaf) } |
        Sort-Object { [version]$_.Name } -Descending | Select-Object -First 1
    if (!$sdk) {throw '请安装 Windows SDK 的 x64 SignTool。'}
    $tool=Join-Path $sdk.FullName 'x64/signtool.exe'
    $auth=Get-AuthenticodeSignature -LiteralPath $tool
    if ($auth.Status -ne 'Valid' -or $auth.SignerCertificate.GetNameInfo('SimpleName',$false) -ne 'Microsoft Corporation') {
        throw '未能核实 Windows SDK 签名工具的 Microsoft 签名。'
    }
    return $tool
}

function Get-LanMcpCodeCertificate {
    param([ValidateSet('CurrentUser','LocalMachine')][string]$Store='CurrentUser')
    $now=Get-Date
    Get-ChildItem -LiteralPath "Cert:\$Store\My" -CodeSigningCert | Where-Object {
        $_.HasPrivateKey -and $_.NotBefore -le $now -and $_.NotAfter -gt $now -and
        $_.Subject -ne $_.Issuer -and
        '1.3.6.1.5.5.7.3.3' -in @($_.Extensions |
            Where-Object { $_ -is [Security.Cryptography.X509Certificates.X509EnhancedKeyUsageExtension] } |
            ForEach-Object { $_.EnhancedKeyUsages.Value })
    }
}

function Get-LanMcpSigningStatus {
    $tool=Get-LanMcpSignTool
    $items=@(foreach ($location in 'CurrentUser','LocalMachine'){
        foreach ($cert in (Get-LanMcpCodeCertificate -Store $location)){
            [pscustomobject]@{Store=$location;Thumbprint=$cert.Thumbprint;Expires=$cert.NotAfter}
        }
    })
    [pscustomobject]@{SignTool=$tool;CertificateCount=$items.Count;Certificates=$items}
}

function Resolve-LanMcpSigningCertificate {
    param([Parameter(Mandatory)][string]$Thumbprint,[ValidateSet('CurrentUser','LocalMachine')][string]$Store)
    $matchesById=@(Get-LanMcpCodeCertificate -Store $Store | Where-Object {$_.Thumbprint -eq $Thumbprint})
    if ($matchesById.Count -ne 1) {throw '找不到指定的有效代码签名证书及对应私钥。未签名。'}
    $cert=$matchesById[0]
    $chain=[Security.Cryptography.X509Certificates.X509Chain]::new()
    try {
        $null=$chain.ChainPolicy.ApplicationPolicy.Add([Security.Cryptography.Oid]::new('1.3.6.1.5.5.7.3.3'))
        $chain.ChainPolicy.RevocationMode='Online'
        $chain.ChainPolicy.RevocationFlag='ExcludeRoot'
        $chain.ChainPolicy.UrlRetrievalTimeout=[TimeSpan]::FromSeconds(15)
        if (!$chain.Build($cert)){throw '代码签名证书的信任链或吊销检查未通过。未签名。'}
    } finally { $chain.Dispose() }
    return $cert
}

function Assert-LanMcpSignature {
    param([string]$Tool,[string]$File,[string]$Thumbprint)
    $signature=Get-AuthenticodeSignature -LiteralPath $File
    if ($signature.Status -ne 'Valid' -or $signature.SignatureType -ne 'Authenticode' -or
        !$signature.TimeStamperCertificate -or $signature.SignerCertificate.Thumbprint -ne $Thumbprint) {
        throw '文件签名无效、签名证书不匹配或缺少可信时间戳。'
    }
    & $Tool verify /pa /all /tw /q $File | Out-Null
    if ($LASTEXITCODE -ne 0) {throw "SignTool 验证未通过，退出码 $LASTEXITCODE。"}
}

function Invoke-LanMcpReleaseSigning {
    param([string]$File,[string]$UnsignedHash,[string]$Thumbprint,[string]$Store)
    $tool=Get-LanMcpSignTool
    $certificate=Resolve-LanMcpSigningCertificate -Thumbprint $Thumbprint -Store $Store
    if ((Get-FileHash -LiteralPath $File -Algorithm SHA256).Hash -ne $UnsignedHash -or
        (Get-AuthenticodeSignature -LiteralPath $File).Status -ne 'NotSigned') {
        throw '待签名副本与已验收的未签名版本不一致。'
    }
    $options=@('sign','/s','My','/sha1',$certificate.Thumbprint,'/fd','SHA256',
        '/tr','http://timestamp.digicert.com','/td','SHA256','/d','远控 MCP',
        '/du','https://github.com/AidenGlow/lan-mcp')
    if ($Store -eq 'LocalMachine') { $options+='/sm' }
    & $tool @options $File | Out-Null
    if ($LASTEXITCODE -ne 0) {throw "签名或时间戳服务未成功，退出码 $LASTEXITCODE。"}
    Assert-LanMcpSignature -Tool $tool -File $File -Thumbprint $certificate.Thumbprint
}
