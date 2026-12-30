#requires -Version 7.0
# 在 rust 目录运行 .\build.ps1 -Offline。-Test 启用本机回环、命名管道和窗口测试。
[CmdletBinding()]
param([switch]$Offline,[switch]$Test,[switch]$CodexTest,[switch]$SshTest,[switch]$BrowserTest)
$ErrorActionPreference='Stop'
$PSNativeCommandUseErrorActionPreference=$true
$project=Split-Path -LiteralPath $PSScriptRoot
$d=Join-Path $project 'build/rust'
$toolchain=Join-Path $d 'toolchain'
$null=New-Item -ItemType Directory -Force -Path "$d/tmp","$d/cargo","$d/target","$project/dist"
$before=@{}
function Set-BuildEnvironment([string] $Name,[string] $Value){
    if (!$before.ContainsKey($Name)) { $before[$Name]=[Environment]::GetEnvironmentVariable($Name) }
    [Environment]::SetEnvironmentVariable($Name,$Value)
}
Push-Location -LiteralPath $PSScriptRoot
try{
    Set-BuildEnvironment TEMP "$d/tmp"
    Set-BuildEnvironment TMP "$d/tmp"
    Set-BuildEnvironment CARGO_HOME "$d/cargo"
    Set-BuildEnvironment CARGO_TARGET_DIR "$d/target"
    Set-BuildEnvironment RUSTUP_HOME "$d/rustup"
    Set-BuildEnvironment CARGO_TERM_COLOR never
    Set-BuildEnvironment CARGO_INCREMENTAL 0
    Set-BuildEnvironment RUSTFLAGS '-C target-feature=+crt-static'
    Set-BuildEnvironment CARGO_HTTP_MULTIPLEXING false
    if ($Offline){Set-BuildEnvironment CARGO_NET_OFFLINE true}
    if (!(Test-Path -LiteralPath "$toolchain/bin/rustc.exe")){ & "$PSScriptRoot/toolchain.ps1" -Offline:$Offline }
    $vswhere=Join-Path ([Environment]::GetFolderPath('ProgramFilesX86')) 'Microsoft Visual Studio/Installer/vswhere.exe'
    if (!(Test-Path -LiteralPath $vswhere)){throw '需要 Visual Studio C++ x64 构建工具及 Windows SDK。'}
    $vs=& $vswhere -products * -latest -requires Microsoft.VisualStudio.Component.VC.Tools.x86.x64 -property installationPath
    $vc=(Get-ChildItem -LiteralPath "$vs/VC/Tools/MSVC" -Directory |Sort-Object { [version]$_.Name } -Descending|Select-Object -First 1).FullName
    $kit=(Get-ItemProperty -LiteralPath 'HKLM:\SOFTWARE\Microsoft\Windows Kits\Installed Roots' -Name KitsRoot10).KitsRoot10.TrimEnd('\')
    $ver=(Get-ChildItem -LiteralPath "$kit/Lib" -Directory | Where-Object {Test-Path -LiteralPath "$kit/bin/$($_.Name)/x64/rc.exe"} |Sort-Object { [version]$_.Name } -Descending|Select-Object -First 1).Name
    if (!$vc -or !$ver){throw '缺少 x64 版 MSVC 或 rc.exe。'}
    Set-BuildEnvironment PATH "$toolchain\bin;$vc\bin\Hostx64\x64;$kit\bin\$ver\x64;$env:PATH"
    Set-BuildEnvironment INCLUDE "$vc\include;$kit\Include\$ver\ucrt;$kit\Include\$ver\um;$kit\Include\$ver\shared;$kit\Include\$ver\winrt"
    Set-BuildEnvironment LIB "$vc\lib\x64;$kit\Lib\$ver\ucrt\x64;$kit\Lib\$ver\um\x64"
    if ((& rustc.exe -V) -notmatch '^rustc 1\.101\.0 '){throw '编译器版本和项目不符。'}
    Set-BuildEnvironment MCP_TEST_BROWSER ""
    if ($Test) {
        & cargo.exe fmt --all -- --check
        & cargo.exe clippy --locked --all-targets -- -D warnings
        & cargo.exe test --locked --bin lan-mcp
        & cargo.exe test --locked --bin lan-mcp windows_pages -- --ignored
        & cargo.exe test --locked --bin lan-mcp own_window_roundtrip -- --ignored
        & cargo.exe test --locked --bin lan-mcp two_window_processes -- --ignored
        & cargo.exe test --locked --bin lan-mcp multiple_paired_windows -- --ignored --nocapture
    }
    if ($SshTest) { & "$PSScriptRoot/tests/openssh.ps1" }
    # 发布构建使用统一的源文件路径前缀，避免依赖库的错误信息带出本机绝对路径。
    # 使用 Cargo 的参数分隔符，路径中有空格也能保持为一个参数。
    $priorFlags=$env:CARGO_ENCODED_RUSTFLAGS
    $flags=@('-C','target-feature=+crt-static',"--remap-path-prefix=$project=/lan-mcp")
    Set-BuildEnvironment CARGO_ENCODED_RUSTFLAGS ($flags -join [char]31)
    try { & cargo.exe build --release --locked }
    finally { [Environment]::SetEnvironmentVariable('CARGO_ENCODED_RUSTFLAGS',$priorFlags) }
    $built="$d/target/release/lan-mcp.exe"
    $publish="$project/dist/远控MCP-Rust.exe"
    if (!(Test-Path -LiteralPath $built)){throw '没有生成 EXE。'}
    $deps=& dumpbin.exe /dependents $built
    $deps|Set-Content -LiteralPath "$d/dependencies.txt" -Encoding utf8
    if ($deps -match '(?i)(python|vcruntime|msvcp|webview).+\.dll'){throw '发布程序依赖额外运行库。'}
    if ($Test) {
        # 候选文件与正式文件共用同一套工具清单、参数和终端自检。
        & "$PSScriptRoot/tests/release.ps1" -BeforePublish
        & "$PSScriptRoot/tests/window.ps1" -Exe $built
    }
    if ($CodexTest -or $BrowserTest) {
        Set-BuildEnvironment MCP_LOCAL_INTEGRATION 1
        Set-BuildEnvironment MCP_TEST_EXE $built
    }
    if ($CodexTest) {
        if ($SshTest) {
            & "$PSScriptRoot/tests/openssh.ps1" -CodexSession
        } else {
            & cargo.exe test --locked --test local_codex
        }
    }
    if ($BrowserTest) {
        # 仅在显式要求浏览器测试时，使用临时配置和本地模拟页面。
        foreach ($browser in 'chrome','edge') {
            Set-BuildEnvironment MCP_TEST_BROWSER $browser
            & "$PSScriptRoot/tests/browser.ps1" -Browser $browser
        }
    }
    $hash=(Get-FileHash -LiteralPath $built -Algorithm SHA256).Hash
    if (!(Test-Path -LiteralPath $publish) -or (Get-FileHash -LiteralPath $publish -Algorithm SHA256).Hash -ne $hash){
        Copy-Item -LiteralPath $built -Destination $publish -Force
    }
    if ((Get-FileHash -LiteralPath $publish -Algorithm SHA256).Hash -ne $hash){throw '发布文件校验失败。'}
    [pscustomobject]@{File=$publish;Bytes=(Get-Item -LiteralPath $publish).Length;SHA256=$hash}|Format-List
}finally{
    foreach($name in $before.Keys){[Environment]::SetEnvironmentVariable($name,$before[$name])}
    Pop-Location
}
