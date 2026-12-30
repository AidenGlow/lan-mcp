#requires -Version 7.0
# 在含中文及空格的全新目录里，只放一份 EXE。仅测试本程序，不启用共享。
[CmdletBinding()]
param([switch]$BeforePublish)
$ErrorActionPreference='Stop'
$PSNativeCommandUseErrorActionPreference=$true
$project=(Resolve-Path -LiteralPath "$PSScriptRoot/../..").Path
$build=Join-Path $project 'build/rust'
$source=if ($BeforePublish) {"$build/target/release/lan-mcp.exe"} else {"$project/dist/远控MCP-Rust.exe"}
$hash=(Get-FileHash -LiteralPath $source -Algorithm SHA256).Hash
$version=(Get-Item -LiteralPath $source).VersionInfo.ProductVersion
$base=(Resolve-Path -LiteralPath "$build/tmp").Path
foreach ($path in @($project,"$project/build",$build,$base,$source)){
    if ((Get-Item -LiteralPath $path -Force).Attributes -band [IO.FileAttributes]::ReparsePoint) {
        throw '请用不包含重解析点的项目目录进行单文件测试。'
    }
}
$id=[guid]::NewGuid().ToString('N')
$dir=Join-Path $base "便携 验收 $id"
$exe=Join-Path $dir '远控MCP-Rust.exe'
$oldTemp=$env:TEMP
$oldTmp=$env:TMP
$null=New-Item -ItemType Directory -Path $dir
$created=$false
try {
    $env:TEMP=$env:TMP=$base
    [IO.File]::Copy($source,$exe,$false)
    $created=$true
    if ((Get-FileHash -LiteralPath $exe).Hash -ne $hash) {throw '临时副本与原始程序不一致。'}
    Push-Location -LiteralPath $dir
    try {
        if (@(Get-ChildItem -LiteralPath $dir -Force).Count -ne 1) {throw '开始时临时目录有额外文件。'}
        $meta=& $exe --self-test | ConvertFrom-Json
        if (!$meta.ok -or $meta.version -ne $version -or $meta.server -cne 'lan_desktop_rust') {throw '便携副本自检失败。'}
        $help=& $exe --ui help | ConvertFrom-Json
        if (!$help.usage.Contains('windows') -or !$help.usage.Contains('open calculator|notepad')) {throw '终端说明不完整。'}
        $requests=@(
            @{jsonrpc='2.0';id=1;method='initialize';params=@{protocolVersion='2025-06-18'}}
            @{jsonrpc='2.0';method='notifications/initialized'}
            @{jsonrpc='2.0';id=2;method='tools/list'}
            @{jsonrpc='2.0';id=3;method='ping'}
        )
        $messages=@($requests | ForEach-Object {$_ | ConvertTo-Json -Depth 8 -Compress} | & $exe --stdio | ForEach-Object {$_ | ConvertFrom-Json -AsHashtable -Depth 32})
        $list=$messages[1].result.tools.name
        if ($messages.Count -ne 3 -or $messages[0].result.serverInfo.version -ne $version -or
            $messages[2].id -ne 3 -or !$messages[2].Contains('result') -or
            $list -cnotcontains 'SharedWindows' -or (Compare-Object -ReferenceObject $meta.tools -DifferenceObject $list -CaseSensitive)) {
            throw '单文件 MCP 初始化、工具清单或心跳失败。'
        }
        & "$PSScriptRoot/window.ps1" -Exe $exe
        $items=@(Get-ChildItem -LiteralPath $dir -Force)
        if ($items.Count -ne 1 -or $items[0].FullName -cne $exe -or (Get-FileHash -LiteralPath $exe).Hash -ne $hash) {
            throw '单文件启动及退出后 EXE 所在目录发生变化。'
        }
        "Windows x64 $version。中文和空格目录仅含 1 个 EXE。自检、终端帮助、MCP 初始化、$($list.Count) 项工具、心跳、界面导航、退出均通过。"
        "程序目录新增 0 项。SHA256=$hash"
    } finally { Pop-Location }
} finally {
    $env:TEMP=$oldTemp
    $env:TMP=$oldTmp
    $folder=Get-Item -LiteralPath $dir -Force
    if ($folder.Parent.FullName -cne $base -or $folder.Name -cne "便携 验收 $id" -or
        ($folder.Attributes -band [IO.FileAttributes]::ReparsePoint)) {throw '临时目录路径已变化，已跳过清理。'}
    if ($created -and (Test-Path -LiteralPath $exe -PathType Leaf) -and (Get-FileHash -LiteralPath $exe).Hash -eq $hash) {
        Remove-Item -LiteralPath $exe
    }
    if (@(Get-ChildItem -LiteralPath $dir -Force).Count -eq 0) {[IO.Directory]::Delete($dir)}
}
