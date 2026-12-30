#requires -Version 7.0
# 打包当前已验收的发布版和离线样例，不包含本机环境、日志、配对信息或用户配置。
$ErrorActionPreference='Stop'
$project=(Resolve-Path -LiteralPath "$PSScriptRoot/..").Path
$dist=(Resolve-Path -LiteralPath "$project/dist").Path
$work=(Resolve-Path -LiteralPath "$project/build/rust/tmp").Path
$exe="$dist/远控MCP-Rust.exe"
& "$PSScriptRoot/tests/release.ps1" | Out-Null
$version=(Get-Item -LiteralPath $exe).VersionInfo.ProductVersion
if($version -notmatch '^\d+\.\d+\.\d+-alpha\.\d+$'){throw '发布版本无效。'}
$output=Join-Path $dist "远控MCP-Rust-$version-试用包.zip"
$temporary=Join-Path $work "portable-$([guid]::NewGuid().ToString('N')).zip"
$files=[ordered]@{
    '远控MCP-Rust.exe'=$exe
    '离线试用页.html'="$PSScriptRoot/docs/try-window.html"
    '使用说明.txt'="$PSScriptRoot/docs/first-run.txt"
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
        $stream=$archive.CreateEntry('SHA256.txt').Open()
        try{$stream.Write($manifest,0,$manifest.Length)} finally{$stream.Dispose()}
    } finally {$archive.Dispose()}
    Test-PortableFiles $temporary
    Move-Item -LiteralPath $temporary -Destination $output
}
Test-PortableFiles $output
[pscustomobject]@{File=$output;Entries=$expected.Count;Bytes=(Get-Item -LiteralPath $output).Length;SHA256=(Get-FileHash -LiteralPath $output -Algorithm SHA256).Hash} | Format-List
