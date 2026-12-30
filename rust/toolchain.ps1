#requires -Version 7.0
# 将构建工具解压到项目内，不修改系统 PATH 或全局 rustup。
[CmdletBinding()]
param([switch]$Offline)
$ErrorActionPreference='Stop'
$PSNativeCommandUseErrorActionPreference=$true
$root=Split-Path -LiteralPath $PSScriptRoot
$tools=Join-Path $root 'build/rust/toolchain'
$cache=Join-Path $root 'build/rust/downloads'
$version='1.101.0'
$triplet='x86_64-pc-windows-msvc'
$hashes=[ordered]@{
    'rustc'='53cc02e86e43f2c41a73a12f4e585ba17421cb3dab492c88cf92152d0a74ac6e'
    'cargo'='1b76b2463ca8f8f1635cbcc423ab392ae3177fa4c4adde185418fc6983b1d43a'
    'rust-std'='449e2e577f4b3418d6e121bd7f17825819ea2c19daae07b8aedfe6ed52d01378'
    'rustfmt'='baa10b42a42547cc82b0b5ec07d9295230a80c824b1dfdbfde9acadd834e6bd3'
    'clippy'='4dfd16bea10e817da89e4552e4d1006c168918f81f4307d87a0197450d703e16'
}
$null=New-Item -ItemType Directory -Path $tools,$cache -Force
foreach($key in $hashes.Keys){
    $name="$key-$version-$triplet"
    $file="$cache/$name.tar.xz"
    if (!(Test-Path -LiteralPath $file)){
        if ($Offline) {throw "离线缓存缺少 $file"}
        & curl.exe -fSL --retry 2 --max-time 240 "https://static.rust-lang.org/dist/2026-12-24/$name.tar.xz" -o $file
    }
    if ((Get-FileHash -LiteralPath $file -Algorithm SHA256).Hash -ne $hashes[$key]){throw "工具包校验失败，停止解压 $key"}
    $paths=switch($key){
        'rustc' {"$name/rustc/bin"; "$name/rustc/lib"}
        'rust-std' {"$name/rust-std-$triplet/lib"}
        'cargo' {"$name/cargo/bin"}
        default {"$name/$key-preview/bin"}
    }
    & tar.exe -xf $file -C $tools --strip-components 2 @paths
}
& "$tools/bin/rustc.exe" -V
& "$tools/bin/cargo.exe" -V
