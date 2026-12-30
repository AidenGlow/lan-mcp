#requires -Version 7.0
# 打包当前已验收的发布版和离线样例，不包含本机环境、日志、配对信息或用户配置。
[CmdletBinding(DefaultParameterSetName='Unsigned')]
param(
    [Parameter(Mandatory,ParameterSetName='Check')][switch]$CheckSigning,
    [Parameter(Mandatory,ParameterSetName='Signed')][switch]$Sign,
    [Parameter(Mandatory,ParameterSetName='Signed')][ValidatePattern('^[a-fA-F0-9]{40}$')][string]$Thumbprint,
    [Parameter(ParameterSetName='Signed')][ValidateSet('CurrentUser','LocalMachine')][string]$Store='CurrentUser'
)
$ErrorActionPreference='Stop'
$PSNativeCommandUseErrorActionPreference=$true
. "$PSScriptRoot/signing.ps1"
if ($CheckSigning) {Get-LanMcpSigningStatus; return}
if ($PSCmdlet.ParameterSetName -eq 'Signed' -and !$Sign){throw '请求签名时必须显式启用 -Sign。'}
$project=(Resolve-Path -LiteralPath "$PSScriptRoot/..").Path
$dist=(Resolve-Path -LiteralPath "$project/dist").Path
$work=(Resolve-Path -LiteralPath "$project/build/rust/tmp").Path
$exe="$dist/远控MCP-Rust.exe"
$candidate=Join-Path $project 'build/rust/target/release/lan-mcp.exe'
$unsignedHash=(Get-FileHash -LiteralPath $candidate -Algorithm SHA256).Hash
if ((Get-FileHash -LiteralPath $exe -Algorithm SHA256).Hash -ne $unsignedHash) {throw '发布程序与构建结果不一致。'}
& "$PSScriptRoot/tests/release.ps1" | Out-Null
$version=(Get-Item -LiteralPath $exe).VersionInfo.ProductVersion
if($version -notmatch '^\d+\.\d+\.\d+-alpha\.\d+$'){throw '发布版本无效。'}
$output=Join-Path $dist "远控MCP-Rust-$version-试用包.zip"
$readme=Join-Path $PSScriptRoot 'docs/first-run.txt'
$temporary=$null
$stage=$null
try {
    if ($Sign) {
        # 在临时目录中对经过验收的副本签名，永不覆盖 dist 中的原版或已发布的文件。
        $destination=Join-Path $dist "signed-$version"
        if (Test-Path -LiteralPath $destination){throw '同版本签名目录已存在，未覆盖。'}
        foreach($dir in @($project,$dist,"$project/build","$project/build/rust",$work)){
            if ((Get-Item -LiteralPath $dir -Force).Attributes -band [IO.FileAttributes]::ReparsePoint) {throw '签名工作目录包含重解析点。'}
        }
        $stage=Join-Path $work ("signing-"+[guid]::NewGuid().ToString('N'))
        $null=New-Item -ItemType Directory -Path $stage
        $publish=Join-Path $stage 'artifacts'
        $null=New-Item -ItemType Directory -Path $publish
        $copy=Join-Path $publish 'lan-mcp.exe'
        Copy-Item -LiteralPath $exe -Destination $copy
        Invoke-LanMcpReleaseSigning -File $copy -UnsignedHash $unsignedHash -Thumbprint $Thumbprint -Store $Store
        $exe=$copy
        $output=Join-Path $publish 'lan-mcp-windows-x64.zip'
        $notice=[IO.File]::ReadAllText($readme).Replace('便携版，未签名','便携版，已使用 Windows Authenticode 签名')
        if ($notice.Contains('未签名')){throw '请核对使用说明中的签名状态。'}
        $readme=Join-Path $stage '使用说明.txt'
        [IO.File]::WriteAllText($readme,$notice,[Text.UTF8Encoding]::new($false))
    } elseif ((Test-Path -LiteralPath $output -PathType Leaf) -and
        (Get-FileHash -LiteralPath $output -Algorithm SHA256).Hash -eq '87CCB481FF5F5A86254A93C3674F7036FFFA23AF66939BCFCBA2ED25B1818523') {
        # 已发布的 alpha.13 试用包单独附带许可，保留原下载文件的校验值。
        $output=Join-Path $dist "远控MCP-Rust-$version-试用包-MIT.zip"
    }
    $temporary=Join-Path $work "portable-$([guid]::NewGuid().ToString('N')).zip"
    $files=[ordered]@{
        '远控MCP-Rust.exe'=$exe
        '离线试用页.html'="$PSScriptRoot/docs/try-window.html"
        '使用说明.txt'=$readme
        'LICENSE.txt'="$project/LICENSE"
        'THIRD-PARTY-NOTICES.txt'="$PSScriptRoot/THIRD-PARTY-NOTICES.txt"
    }
    $expected=[ordered]@{}
    foreach($entry in $files.GetEnumerator()) {
        $expected[$entry.Key]=(Get-FileHash -LiteralPath $entry.Value -Algorithm SHA256).Hash
    }
    $utf8=[Text.UTF8Encoding]::new($false)
    $lines=$expected.GetEnumerator() | ForEach-Object { "$($_.Value)  $($_.Key)" }
    $manifest=$utf8.GetBytes(($lines -join [Environment]::NewLine)+[Environment]::NewLine)
    $expected['SHA256.txt']=[Convert]::ToHexString([Security.Cryptography.SHA256]::HashData($manifest))
    function Test-PortableFiles([string]$Path) {
        $archive=[IO.Compression.ZipFile]::OpenRead($Path)
        try {
            if ($archive.Entries.Count -ne $expected.Count) { throw '包内文件数不符。' }
            foreach($item in $expected.GetEnumerator()) {
                $part=$archive.GetEntry($item.Key)
                if ($null -eq $part) { throw "包内缺少 $($item.Key)" }
                $stream=$part.Open()
                try {$hash=[Convert]::ToHexString([Security.Cryptography.SHA256]::HashData($stream))}finally{$stream.Dispose()}
                if($hash -ne $item.Value) { throw "包内摘要不符 $($item.Key)" }
            }
        } finally {$archive.Dispose()}
    }
    if (!(Test-Path -LiteralPath $output)) {
        $archive=[IO.Compression.ZipFile]::Open($temporary,[IO.Compression.ZipArchiveMode]::Create,$utf8)
        try {
            foreach($entry in $files.GetEnumerator()){
                $null=[IO.Compression.ZipFileExtensions]::CreateEntryFromFile($archive,$entry.Value,$entry.Key,[IO.Compression.CompressionLevel]::Optimal)
            }
            # 相同文件重复打包时，保留输入文件时间，让校验表沿用其中最新的时间。
            $latest=($files.Values | ForEach-Object { (Get-Item -LiteralPath $_).LastWriteTime } |
                Sort-Object -Descending | Select-Object -First 1)
            $index=$archive.CreateEntry('SHA256.txt')
            $index.LastWriteTime=[DateTimeOffset]::new($latest)
            $stream=$index.Open()
            try{$stream.Write($manifest,0,$manifest.Length)} finally{$stream.Dispose()}
        } finally {$archive.Dispose()}
        Test-PortableFiles $temporary
        [IO.File]::Move($temporary,$output)
    }
    Test-PortableFiles $output
    if ($Sign) {
        # 先核对压缩包内签名副本的一致性，再原子发布整套资产。
        if ((Get-FileHash -LiteralPath $copy).Hash -ne $expected['远控MCP-Rust.exe'] -or
            (Get-FileHash -LiteralPath $candidate).Hash -ne $unsignedHash) {throw '打包时程序内容已发生变化。'}
        Assert-LanMcpSignature -Tool (Get-LanMcpSignTool) -File $copy -Thumbprint $Thumbprint
        Copy-Item -LiteralPath "$project/LICENSE" -Destination "$publish/LICENSE.txt"
        $sums=foreach ($name in 'lan-mcp.exe','lan-mcp-windows-x64.zip','LICENSE.txt'){
            (Get-FileHash -LiteralPath (Join-Path $publish $name) -Algorithm SHA256).Hash.ToLowerInvariant()+'  '+$name
        }
        [IO.File]::WriteAllLines("$publish/SHA256SUMS.txt",[string[]]$sums,$utf8)
        [IO.Directory]::Move($publish,$destination)
        $output=Join-Path $destination 'lan-mcp-windows-x64.zip'
    }
    [pscustomobject]@{File=$output;Entries=$expected.Count;Signed=[bool]$Sign;Bytes=(Get-Item -LiteralPath $output).Length;SHA256=(Get-FileHash -LiteralPath $output -Algorithm SHA256).Hash} | Format-List
} finally {
    # 只清除本次调用在项目临时目录中创建的已知文件，不递归删除任意内容。
    if ($temporary -and [IO.File]::Exists($temporary)){[IO.File]::Delete($temporary)}
    if ($stage -and [IO.Directory]::Exists($stage) -and
        [IO.Path]::GetDirectoryName($stage) -eq $work -and
        [IO.Path]::GetFileName($stage) -cmatch '^signing-[0-9a-f]{32}$' -and
        !((Get-Item -LiteralPath $stage -Force).Attributes -band [IO.FileAttributes]::ReparsePoint)){
        $part=Join-Path $stage 'artifacts'
        if ([IO.Directory]::Exists($part) -and !((Get-Item -LiteralPath $part -Force).Attributes -band [IO.FileAttributes]::ReparsePoint)){
            foreach($name in 'lan-mcp.exe','lan-mcp-windows-x64.zip','LICENSE.txt','SHA256SUMS.txt'){
                [IO.File]::Delete((Join-Path $part $name))
            }
            [IO.Directory]::Delete($part)
        }
        [IO.File]::Delete((Join-Path $stage '使用说明.txt'))
        [IO.Directory]::Delete($stage)
    }
}
