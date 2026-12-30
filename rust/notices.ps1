#requires -Version 7.0
# 取自本机已锁定的 Cargo 源码。按文本去重，保留各自的来源文件和包版本。
$ErrorActionPreference='Stop'
$PSNativeCommandUseErrorActionPreference=$true
$deps=& cargo.exe tree --locked --offline --target x86_64-pc-windows-msvc --prefix none --format '{p}' --edges normal | ForEach-Object { ($_ -split ' ')[0..1] -join ' ' } | Sort-Object -Unique
$meta=& cargo.exe metadata --locked --offline --filter-platform x86_64-pc-windows-msvc --format-version 1 | ConvertFrom-Json
$index=[ordered]@{}
foreach($item in $meta.packages) {
    $key="$($item.name) v$($item.version)"
    if ($item.name -eq 'lan-mcp' -or $deps -notcontains $key) {continue}
    $files=Get-ChildItem -LiteralPath (Split-Path -LiteralPath $item.manifest_path) -File | Where-Object {$_.Name -match '^(LICENSE|COPYRIGHT|NOTICE)'}
    if ($files.Name -contains 'LICENSE-MIT'){
        $files=$files |Where-Object {$_.Name -match '^(LICENSE-(MIT|UNICODE)|COPYRIGHT|NOTICE)'}
    }
    if (!$files){throw "缺少第三方许可 $key"}
    foreach($file in $files){
        $text=[IO.File]::ReadAllText($file.FullName).Replace("`r`n","`n").TrimEnd()
        $hash=[Convert]::ToHexString([Security.Cryptography.SHA256]::HashData([Text.Encoding]::UTF8.GetBytes($text)))
        if (!$index.Contains($hash)){$index[$hash]=@{Sources=@();Text=$text}}
        $index[$hash].Sources+="$key    $($file.Name)"
    }
}
$lines=@('远控MCP · Rust 版第三方声明', '下列许可和声明来自 Cargo.lock 对应的库。重复文本合并列出来源。','')
foreach($entry in $index.Values){
    $lines+='----------------------------------------------------------------'
    $lines+=$entry.Sources
    $lines+=''
    $lines+=$entry.Text
    $lines+=''
}
$lines+='----------------------------------------------------------------'
$lines+='Windows-MCP 参考项目'
$lines+=''
$lines+=[IO.File]::ReadAllText((Join-Path $PSScriptRoot '../Windows-MCP-LICENSE.md')).TrimEnd()
$lines+=''
$file=Join-Path $PSScriptRoot 'THIRD-PARTY-NOTICES.txt'
$text=($lines -join "`n").Replace("`r`n","`n")
if (!(Test-Path -LiteralPath $file) -or [IO.File]::ReadAllText($file) -cne $text){
    [IO.File]::WriteAllText($file,$text,[Text.UTF8Encoding]::new($false))
}
