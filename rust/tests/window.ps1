#requires -Version 7.0
# 使用发布版的隐藏窗口，只读取本程序的客户区。不会共享本机、发现设备或打开系统设置。
[CmdletBinding()]
param([string] $Exe,[switch] $Capture)
$ErrorActionPreference = 'Stop'
$project = (Resolve-Path -LiteralPath "$PSScriptRoot/../..").Path
if (!$Exe) { $Exe = "$project/dist/远控MCP-Rust.exe" }
$Exe = (Resolve-Path -LiteralPath $Exe).Path
if (!$Exe.StartsWith("$project\",[StringComparison]::OrdinalIgnoreCase)) { throw '仅测试项目内的程序。' }
$env:TEMP = $env:TMP = "$project/build/rust/tmp"
$shots = "$project/build/rust/screens"
New-Item -Path $shots,$env:TEMP -ItemType Directory -Force | Out-Null
Add-Type -AssemblyName System.Drawing
if (!('McpUiCheck' -as [type])) {
Add-Type -TypeDefinition @'
using System;
using System.Runtime.InteropServices;
public static class McpUiCheck {
    [StructLayout(LayoutKind.Sequential)] public struct Rect { public int x,y,w,h; }
    private delegate bool EnumCall(IntPtr hwnd,IntPtr data);
    [DllImport("user32.dll")] private static extern bool EnumWindows(EnumCall cb, IntPtr data);
    [DllImport("user32.dll")] private static extern uint GetWindowThreadProcessId(IntPtr h,out uint pid);
    [DllImport("user32.dll",CharSet=CharSet.Unicode)] private static extern int GetClassName(IntPtr h,System.Text.StringBuilder s,int n);
    [DllImport("user32.dll")] public static extern bool GetClientRect(IntPtr h,out Rect r);
    [DllImport("user32.dll")] public static extern IntPtr GetDlgItem(IntPtr w,int id);
    [DllImport("user32.dll")] public static extern bool IsWindowEnabled(IntPtr h);
    [DllImport("user32.dll")] public static extern IntPtr GetNextDlgTabItem(IntPtr window,IntPtr control,bool previous);
    [DllImport("user32.dll")] public static extern bool PrintWindow(IntPtr w,IntPtr dc,uint flags);
    [DllImport("user32.dll")] public static extern int GetSystemMetrics(int id);
    [DllImport("user32.dll")] public static extern bool SetWindowPos(IntPtr w,IntPtr after,int x,int y,int width,int height,uint flags);
    [DllImport("user32.dll")] public static extern bool GetWindowRect(IntPtr w,out Rect r);
    [DllImport("user32.dll",CharSet=CharSet.Unicode)] public static extern bool PostMessage(IntPtr h,uint m,IntPtr w,IntPtr l);
    [DllImport("user32.dll")] public static extern IntPtr SetThreadDpiAwarenessContext(IntPtr context);
    public static IntPtr Find(int id) {
        IntPtr window=IntPtr.Zero;
        EnumWindows((h,p)=>{
            uint pid;
            GetWindowThreadProcessId(h,out pid);
            if (pid!=id) return true;
            var s=new System.Text.StringBuilder(128);
            GetClassName(h,s,128);
            if(s.ToString()!="LanMcpNativeV2")return true;
            window=h;return false;
        },IntPtr.Zero);
        return window;
    }
}
'@
}
function Test-McpText([Drawing.Bitmap]$Bitmap,[int]$Left,[int]$Top,[int]$Width,[int]$Height) {
    $scale=$Bitmap.Width/732
    $dark=$Bitmap.GetPixel(8,8).GetBrightness() -lt 0.5
    $inks=0
    for($y=$Top;$y -lt $Top+$Height;$y+=2) {
        for($x=$Left;$x -lt $Left+$Width;$x+=2) {
            $value=$Bitmap.GetPixel([int]($x*$scale),[int]($y*$scale)).GetBrightness()
            if(($dark -and $value -gt 0.60) -or (!$dark -and $value -lt 0.44)) {$inks++}
        }
    }
    return $inks -gt 10
}
function Save-McpWindow([IntPtr] $Handle, [string] $Name) {
    $rect = [McpUiCheck+Rect]::new()
    if (![McpUiCheck]::GetClientRect($Handle,[ref]$rect)) {throw '无窗口客户区。'}
    $image = [Drawing.Bitmap]::new($rect.w,$rect.h,[Drawing.Imaging.PixelFormat]::Format24bppRgb)
    $graphics = [Drawing.Graphics]::FromImage($image)
    try {
        $painted=$false
        for ($attempt=0; $attempt -lt 10; $attempt++){
            $dc=$graphics.GetHdc()
            try {
                if (![McpUiCheck]::PrintWindow($Handle,$dc,1)) {throw '程序未响应打印请求。'}
            } finally { $graphics.ReleaseHdc($dc) }
            $bg=$image.GetPixel(8,8)
            $main=$image.GetPixel([int]($rect.w*0.6),[int]($rect.h*0.68))
            if($bg.ToArgb() -ne $main.ToArgb() -and $bg.GetBrightness() -gt 0.02){$painted=$true;break}
            Start-Sleep -Milliseconds 50
        }
        if (!$painted){throw "发布版 $Name 未绘制有效画面。"}
        if (($Name -like '*-dark') -ne ($bg.GetBrightness() -lt 0.5)){throw "发布版 $Name 明暗主题不符。"}
        $image.Save("$shots/$Name.png",[Drawing.Imaging.ImageFormat]::Png)
        if (!(Test-McpText $image 70 110 185 38)) {throw "发布版 $Name 缺失标题。"}
        if ($Name -like '*checks*'){
            if (!(Test-McpText $image 117 197 123 25)) {throw "发布版 $Name 缺失地址检查。"}
            if (!(Test-McpText $image 117 374 160 26)) {throw "发布版 $Name 缺失服务检查。"}
        } elseif ($Name -like '*history*'){
            if (!(Test-McpText $image 275 290 182 35)) {throw "发布版 $Name 缺失空记录说明。"}
        } elseif ($Name -like '*setup*'){
            if (!(Test-McpText $image 104 201 100 29)) {throw "发布版 $Name 缺失服务说明。"}
        } else {
            if (!(Test-McpText $image 315 309 110 46)) {throw "发布版 $Name 缺失共享权限。"}
            if (!(Test-McpText $image 285 443 110 31)) {throw "发布版 $Name 缺失服务状态。"}
            if (!(Test-McpText $image 491 443 110 31)) {throw "发布版 $Name 缺失权限摘要。"}
        }
        "$Name $($rect.w)x$($rect.h)"
    } finally {
        $graphics.Dispose()
        $image.Dispose()
    }
}
function Wait-McpControl([int] $Control) {
    for ($try=0; $try -lt 80; $try++) {
        $elem=[McpUiCheck]::GetDlgItem($h,$Control)
        if ($elem -ne [IntPtr]::Zero) { return $elem }
        Start-Sleep -Milliseconds 60
    }
    throw "窗口内缺少控件 $Control"
}
$oldContext=[McpUiCheck]::SetThreadDpiAwarenessContext([IntPtr](-4))
$timer=[Diagnostics.Stopwatch]::StartNew()
$process=Start-Process -FilePath $Exe -WorkingDirectory (Split-Path -Parent $Exe) -WindowStyle Hidden -PassThru
$h=[IntPtr]::Zero
try {
    for ($try=0;$try -lt 120;$try++) {
        if ($process.HasExited) {throw "窗口提前退出 $($process.ExitCode)"}
        $h=[McpUiCheck]::Find($process.Id)
        if ($h -ne [IntPtr]::Zero){break}
        Start-Sleep -Milliseconds 20
    }
    if ($h -eq [IntPtr]::Zero) {throw '未找到该进程的测试窗口。'}
    $helpButton=Wait-McpControl 16
    $null=Wait-McpControl 78
    if ($Capture) {
        # PrintWindow 可在隐藏状态下返回全黑。仅把被测程序移至虚拟桌面左侧以外，禁止激活。
        $left=[McpUiCheck]::GetSystemMetrics(76)
        $rect=[McpUiCheck+Rect]::new()
        if (![McpUiCheck]::GetWindowRect($h,[ref]$rect)){throw '无法确认窗口位置。'}
        $away=$left-($rect.w-$rect.x)-256
        if (![McpUiCheck]::SetWindowPos($h,0,$away,$rect.y,0,0,0x15)) {throw '无法移至屏幕外。'}
        if (![McpUiCheck]::GetWindowRect($h,[ref]$rect) -or $rect.w -gt $left){throw '未移至屏幕外，已终止取图。'}
        if (![McpUiCheck]::SetWindowPos($h,0,0,0,0,0,0x57)){throw '无法启动离屏绘制。'}
        $helpButton=Wait-McpControl 16
    }
    "Host controls present at $($timer.ElapsedMilliseconds) ms"
    if ([McpUiCheck]::IsWindowEnabled((Wait-McpControl 22))) {throw '未选择文件夹时不应开放写入。'}
    if (![McpUiCheck]::PostMessage((Wait-McpControl 44),245,0,0)){throw '无法打开连接检查。'}
    $null=Wait-McpControl 47
    if ($Capture){Save-McpWindow $h 'release-host-checks'}
    if (![McpUiCheck]::PostMessage((Wait-McpControl 9107),245,0,0)){throw '无法从连接检查返回。'}
    $null=Wait-McpControl 44
    if (![McpUiCheck]::PostMessage((Wait-McpControl 45),245,0,0)){throw '无法打开操作记录。'}
    $null=Wait-McpControl 54
    if ($Capture){Save-McpWindow $h 'release-history-empty'}
    if (![McpUiCheck]::PostMessage((Wait-McpControl 9107),245,0,0)){throw '无法从操作记录返回。'}
    $helpButton=Wait-McpControl 16
    'EXE local checks and empty history OK'
    if (![McpUiCheck]::PostMessage($helpButton,245,0,0)){throw '无法打开帮助。'}
    $null=Wait-McpControl 24
    $null=Wait-McpControl 81
    if ([McpUiCheck]::GetDlgItem($h,290) -ne [IntPtr]::Zero) {throw '仅打开设置不应执行任何管理员步骤。'}
    if ($Capture){Save-McpWindow $h 'release-setup'}
    $null=[McpUiCheck]::PostMessage((Wait-McpControl 11),245,0,0)
    $null=Wait-McpControl 16
    if ($Capture){
        Save-McpWindow $h 'release-host'
        if ([McpUiCheck]::GetNextDlgTabItem($h,(Wait-McpControl 11),$false) -ne (Wait-McpControl 12)){throw '键盘无法切换到主控端。'}
        if ([McpUiCheck]::GetNextDlgTabItem($h,(Wait-McpControl 19),$false) -ne (Wait-McpControl 20)){throw '键盘无法访问文件夹按钮。'}
        $oldTheme=Wait-McpControl 9104
        if (![McpUiCheck]::PostMessage($oldTheme,245,0,0)){throw '主题按钮无响应。'}
        for ($n=0;$n -lt 80;$n++){
            if ([McpUiCheck]::GetDlgItem($h,9104) -ne $oldTheme){break}
            Start-Sleep -Milliseconds 40
        }
        $null=Wait-McpControl 16
        Save-McpWindow $h 'release-host-dark'
        'EXE keyboard order and theme OK'
    }
    'EXE host -> OpenSSH check -> host OK'
} finally {
    if ($h -ne [IntPtr]::Zero) { $null=[McpUiCheck]::PostMessage($h,16,0,0) }
    if (!$process.WaitForExit(3500)) { $process.Kill(); throw '测试窗口未能按时关闭。' }
    if ($process.ExitCode -ne 0) {throw "发布版退出码 $($process.ExitCode)"}
    $null=[McpUiCheck]::SetThreadDpiAwarenessContext($oldContext)
}
