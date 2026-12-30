#requires -Version 7.0
# 只读验收同目录新发布的 Rust 程序。所有失败参数都在本机解析阶段拒绝。
param([switch]$BeforePublish)
$ErrorActionPreference='Stop'
$PSNativeCommandUseErrorActionPreference=$true
$project=(Resolve-Path -LiteralPath "$PSScriptRoot/../..").Path
$candidate=(Resolve-Path -LiteralPath "$project/build/rust/target/release/lan-mcp.exe").Path
$exe=if ($BeforePublish) {$candidate} else {(Resolve-Path -LiteralPath "$project/dist/远控MCP-Rust.exe").Path}
$env:TEMP=$env:TMP="$project/build/rust/tmp"
$meta=& $exe --self-test | ConvertFrom-Json
$required=@('CommandList','CommandRun','FileList','FileRead','FileWrite','FileManage','FileEdit','FileSearch','PowerShell',
    'CommandStart','CommandJobs','CommandResult','CommandCancel','ConnectionStatus','Click','Scroll','Locate','AdjustSlider','FillSearch',
    'FileHistory','FileDiff','FileRestore','Snapshot','Screenshot','Window','SharedWindows','OpenApp','MovePointer','DragSlider','FillText')
if (!$meta.ok -or $meta.server -cne 'lan_desktop_rust' -or $meta.tools.Count -ne $required.Count -or (Compare-Object $required $meta.tools -CaseSensitive)) {throw '发布程序自检结果不符。'}
$version=(Get-Item -LiteralPath $exe).VersionInfo
if ($version.ProductVersion -ne $meta.version -or $version.FileVersion -ne $meta.version) {throw '文件版本和程序版本不一致。'}
$meta | ConvertTo-Json -Compress
$reader=[IO.BinaryReader]::new([IO.File]::OpenRead($exe))
try {
    $reader.BaseStream.Position=60
    $reader.BaseStream.Position=$reader.ReadUInt32()
    if ($reader.ReadUInt32() -ne 0x4550 -or $reader.ReadUInt16() -ne 0x8664) {throw '不是 Windows x64 程序。'}
} finally {$reader.Dispose()}
$help=& $exe --ui help | ConvertFrom-Json
if ($help.scope -notlike '*配对窗口*') {throw '终端说明缺少配对范围。'}
foreach ($op in 'click','scroll','locate','slider','search','pointer','drag-slider','fill') {
    if ($help.usage -notlike "*$op <control_id>*") { throw "终端入口缺少 $op。" }
}
foreach($entry in 'status','snapshot','info','click','scroll','locate','slider','search','result','windows','window','pointer','fill','drag-slider','open') {
    if ($help.usage -notlike "*$entry*") {throw "缺少命令 $entry"}
}
$token='0123456789abcdef'
function Test-LocalRejection([string[]]$Parameters){
    $PSNativeCommandUseErrorActionPreference=$false
    $message=& $exe --ui @Parameters | ConvertFrom-Json
    if ($LASTEXITCODE -ne 1 -or !$message.error) {throw '无效参数未被正确拒绝。'}
}
Test-LocalRejection @('locate','120','200')
Test-LocalRejection @('slider',$token,'0.5')
Test-LocalRejection @('slider',$token,'1000001')
Test-LocalRejection @('search',$token,('过长'*13))
Test-LocalRejection @('search',$token,'公开词','submit')
Test-LocalRejection @('search',$token,'示例;其他')
Test-LocalRejection @('type','文字')
Test-LocalRejection @('scroll',$token,'left')
Test-LocalRejection @('window','bad','activate')
Test-LocalRejection @('window',$token,'close')
Test-LocalRejection @('open','notepad','anything')
Test-LocalRejection @('open','other')
Test-LocalRejection @('fill',$token,"bad`ntext")
Test-LocalRejection @('pointer','100','100')
Test-LocalRejection @('drag-slider',$token,'101')
'终端帮助、15 组无效参数拒绝通过。'
$requests=@(
    @{jsonrpc='2.0';id=1;method='initialize';params=@{protocolVersion='2025-06-18'}}
    @{jsonrpc='2.0';method='notifications/initialized'}
    @{jsonrpc='2.0';id=2;method='tools/list'}
    @{jsonrpc='2.0';id=3;method='tools/call';params=@{name='Locate';arguments=@{x=1;y=2}}}
    @{jsonrpc='2.0';id=4;method='tools/call';params=@{name='FillSearch';arguments=@{control_id=$token;text='a';submit=$true}}}
    @{jsonrpc='2.0';id=5;method='tools/call';params=@{name='AdjustSlider';arguments=@{control_id=$token;value=0.5}}}
    @{jsonrpc='2.0';id=6;method='tools/call';params=@{name='Snapshot';arguments=@{inspection=$true}}}
    @{jsonrpc='2.0';id=7;method='tools/call';params=@{name='SharedWindows';arguments=@{all=$true}}}
    @{jsonrpc='2.0';id=8;method='tools/call';params=@{name='OpenApp';arguments=@{app='notepad';file='x'}}}
    @{jsonrpc='2.0';id=9;method='tools/call';params=@{name='MovePointer';arguments=@{x=2;y=2}}}
    @{jsonrpc='2.0';id=10;method='tools/call';params=@{name='DragSlider';arguments=@{control_id=$token;percent=101}}}
    @{jsonrpc='2.0';id=11;method='tools/call';params=@{name='FillText';arguments=@{control_id=$token;text='note';submit=$true}}}
    @{jsonrpc='2.0';id=12;method='tools/call';params=@{name='Window';arguments=@{window_id='bad';action='activate'}}}
    @{jsonrpc='2.0';id=13;method='ping'}
)
$responses=@($requests | ForEach-Object {$_ | ConvertTo-Json -Depth 8 -Compress} | & $exe --stdio | ForEach-Object {$_ | ConvertFrom-Json -AsHashtable -Depth 32})
if ($responses.Count -ne 13 -or $responses[0].result.serverInfo.version -ne $meta.version -or $responses[0].result.serverInfo.name -ne $meta.server -or $responses[12].id -ne 13 -or $responses[12].Contains('error')) {throw 'MCP stdio 初始化或心跳失败。'}
$tools=$responses[1].result.tools
if ($tools.Count -ne $required.Count -or (Compare-Object $required $tools.name -CaseSensitive) -or ($tools.name|Sort-Object -Unique).Count -ne $required.Count) {throw 'MCP 工具清单不符。'}
foreach($name in 'Locate','AdjustSlider','FillSearch','DragSlider','MovePointer','FillText') {
    $spec=@($tools|Where-Object {$_.name -eq $name})
    if ($spec.Count -ne 1 -or $spec[0].inputSchema.additionalProperties -ne $false -or $spec[0].inputSchema.required -notcontains 'control_id'){throw "$name 工具约束不完整。"}
}
foreach($n in 2..11) {
    if ($responses[$n].result.isError -ne $true -or $responses[$n].id -ne ($n+1)) {throw 'MCP 参数错误没有被拒绝。'}
}
"MCP stdio 初始化、$($required.Count) 项工具、10 组无效参数拒绝和心跳通过。"
# GUI 子系统的输出须显式接管管道。对原始字节做核对，不受换行或控制台编码影响。
$start=[Diagnostics.ProcessStartInfo]::new($exe,'--notices')
$start.UseShellExecute=$false
$start.CreateNoWindow=$true
$start.RedirectStandardOutput=$true
$child=[Diagnostics.Process]::Start($start)
try {
    $embedded=[Convert]::ToHexString([Security.Cryptography.SHA256]::HashData($child.StandardOutput.BaseStream))
    if (!$child.WaitForExit(10000) -or $child.ExitCode -ne 0) {throw '读取第三方声明失败。'}
} finally {
    $child.Dispose()
}
$expected=(Get-FileHash -LiteralPath "$PSScriptRoot/../THIRD-PARTY-NOTICES.txt" -Algorithm SHA256).Hash
if($embedded -ne $expected) {throw '内嵌第三方声明与本地版本不一致。'}
'内嵌第三方声明与项目文件的字节摘要一致。'
$hash=(Get-FileHash -LiteralPath $exe -Algorithm SHA256).Hash
if ($hash -ne (Get-FileHash -LiteralPath $candidate -Algorithm SHA256).Hash){throw '发布文件与构建产物不一致。'}
"Windows x64 $($meta.version) bytes=$((Get-Item -LiteralPath $exe).Length) SHA256=$hash"
