#requires -Version 7.0
# 仅由打包入口显式调用。隔离的浏览器子进程可能比测试程序更晚释放管道。
# 直接运行本项目的测试产物，按进程退出码及完整结束记录判定，不等待后台管道 EOF。
param([Parameter(Mandatory)][ValidateSet('chrome','edge')][string]$Browser)
$ErrorActionPreference='Stop'
$PSNativeCommandUseErrorActionPreference=$true
$base=(Resolve-Path -LiteralPath "$PSScriptRoot/../../build/rust").Path
if ($env:MCP_LOCAL_INTEGRATION -ne '1' -or $env:MCP_TEST_BROWSER -ne $Browser -or
    [IO.Path]::GetFullPath($env:CARGO_TARGET_DIR) -ne (Join-Path $base 'target') -or [IO.Path]::GetFullPath($env:TEMP) -ne (Join-Path $base 'tmp')) {
    throw '需要从项目构建环境启动隔离浏览器联调。'
}
$artifacts=& cargo.exe test --locked --test local_codex --no-run --message-format=json
$exe=$artifacts | ForEach-Object {$_ | ConvertFrom-Json} | Where-Object {$_.target.name -eq 'local_codex' -and $_.executable -and $_.profile.test} | Select-Object -Last 1 -ExpandProperty executable
if (!$exe) {throw '没有构建本机联调程序。'}
$exe=(Resolve-Path -LiteralPath $exe).Path
$target=(Resolve-Path -LiteralPath "$base/target").Path
if (!$exe.StartsWith($target+'\',[StringComparison]::OrdinalIgnoreCase) -or [IO.Path]::GetFileName($exe) -notmatch '^local_codex-[a-f0-9]+\.exe$') {
    throw '拒绝运行项目构建目录之外的文件。'
}
$run=[Guid]::NewGuid().ToString('N')
$out="$base/tmp/browser-$Browser-$run.log"
$err="$base/tmp/browser-$Browser-$run.err"
$p=Start-Process -FilePath $exe -PassThru -WindowStyle Hidden -WorkingDirectory "$PSScriptRoot/.." -RedirectStandardOutput $out -RedirectStandardError $err
try {
    if (!$p.WaitForExit(180000)) {
        $p.Kill($true)
        throw "$Browser 测试超时。"
    }
    for ($i=0;$i -lt 30;$i++){
        $lines=@(Get-Content -LiteralPath $out -Encoding utf8)
        if ($lines -contains "浏览器隔离联调完成 $Browser") {break}
        Start-Sleep -Milliseconds 100
    }
    $lines
    if ($p.ExitCode -ne 0 -or $lines -notcontains "浏览器隔离联调完成 $Browser") {
        Get-Content -LiteralPath $err -Encoding utf8 -Tail 14
        throw "$Browser 测试缺少结束记录或退出码异常 $($p.ExitCode)。"
    }
} finally {
    $p.Dispose()
}
