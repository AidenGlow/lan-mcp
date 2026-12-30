//! 独立于配对与 MCP 的本机 OpenSSH 向导。只接受枚举操作，逐项确认，每一次提权均交由 Windows。
use crate::{
    common::wide,
    system::{self, Service},
};
use std::{
    io::Read,
    net::{Ipv4Addr, SocketAddr, TcpStream},
    ptr::null,
    thread,
    time::{Duration, Instant},
};
use windows_sys::{
    Win32::{
        Foundation::{CloseHandle, ERROR_CANCELLED, GetLastError, WAIT_OBJECT_0},
        System::{
            Com::{COINIT_APARTMENTTHREADED, CoInitializeEx, CoUninitialize},
            Threading::{GetExitCodeProcess, WaitForSingleObject},
        },
        UI::{
            Shell::{
                SEE_MASK_NOASYNC, SEE_MASK_NOCLOSEPROCESS, SHELLEXECUTEINFOW, ShellExecuteExW,
            },
            WindowsAndMessaging::SW_SHOWNORMAL,
        },
    },
    core::w,
};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Step {
    InstallServer,
    InstallClient,
    Restrict,
    Manual,
    Start,
    Verify,
    Stop,
}
#[derive(Debug, PartialEq, Eq)]
pub enum Progress {
    Next(Step),
    Done(&'static str),
}

/// 仅允许收紧 Windows 已启用的标准 TCP/22 入站规则。不存在、已禁用、受策略管理或非标准时原样保留。
/// 脚本是固定的系统组件调用，既不拼接参数，也不读取网络输入、项目文件或用户配置。
const RULE: &str = concat!(
    "-NoLogo -NoProfile -NonInteractive -Command \"",
    "$ErrorActionPreference='Stop'; $PSModuleAutoLoadingPreference='None'; ",
    "try { Import-Module ([Environment]::SystemDirectory+'\\WindowsPowerShell\\v1.0\\Modules\\NetSecurity\\NetSecurity.psd1'); ",
    "$r=@(NetSecurity\\Get-NetFirewallRule -Name 'OpenSSH-Server-In-TCP' -PolicyStore PersistentStore -ErrorAction SilentlyContinue); ",
    "if($r.Count -ne 1){exit 41}; $r=$r[0]; ",
    "if($r.Enabled -ne 'True' -or $r.Direction -ne 'Inbound' -or $r.Action -ne 'Allow'){exit 42}; ",
    "$port=$r | NetSecurity\\Get-NetFirewallPortFilter; $addr=$r | NetSecurity\\Get-NetFirewallAddressFilter; ",
    "if($port.Protocol -ne 'TCP' -or ($port.LocalPort -join ',') -ne '22'){exit 43}; ",
    "if($r.Profile.ToString() -notin @('Any','Private') -or ($addr.RemoteAddress -join ',') -notin @('Any','LocalSubnet')){exit 44}; ",
    "if($r.Profile.ToString() -ne 'Private' -or ($addr.RemoteAddress -join ',') -ne 'LocalSubnet'){",
    "NetSecurity\\Set-NetFirewallRule -Name 'OpenSSH-Server-In-TCP' -PolicyStore PersistentStore -Profile Private -RemoteAddress LocalSubnet -ErrorAction Stop }; ",
    "$active=@(NetSecurity\\Get-NetFirewallRule -Name 'OpenSSH-Server-In-TCP' -PolicyStore ActiveStore); ",
    "if($active.Count -ne 1){exit 45}; $check=$active[0]; ",
    "if($check.Enabled -ne 'True' -or $check.Direction -ne 'Inbound' -or $check.Action -ne 'Allow'){exit 45}; ",
    "$tcp=$check | NetSecurity\\Get-NetFirewallPortFilter; $remote=$check | NetSecurity\\Get-NetFirewallAddressFilter; ",
    "if($tcp.Protocol -ne 'TCP' -or ($tcp.LocalPort -join ',') -ne '22'){exit 45}; ",
    "if($check.Profile.ToString() -ne 'Private' -or ($remote.RemoteAddress -join ',') -ne 'LocalSubnet'){exit 45}; ",
    "exit 0 } catch { exit 46 }\""
);

impl Step {
    pub fn title(self) -> &'static str {
        match self {
            Self::InstallServer => "安装 OpenSSH 服务器",
            Self::InstallClient => "安装 OpenSSH 客户端",
            Self::Restrict => "限制 SSH 入站范围",
            Self::Manual => "允许手动启动服务",
            Self::Start => "启动 OpenSSH 服务",
            Self::Verify => "核对本机 SSH 服务",
            Self::Stop => "停止 OpenSSH 服务",
        }
    }
    pub fn explanation(self) -> &'static str {
        match self {
            Self::InstallServer => {
                "通过 Windows 可选功能安装微软 OpenSSH Server。安装会保留在系统中，可能需要联网或重启。Windows 可能同时创建并启用 TCP 22 入站规则。\n\n下一步会单独征求同意，将标准规则限制在专用网络的本地子网。此处取消不会安装。"
            }
            Self::InstallClient => {
                "通过 Windows 可选功能安装微软 OpenSSH 客户端（ssh 和 sftp）。可能需要联网或重启。不会安装服务器。"
            }
            Self::Restrict => {
                "把 Windows 已启用的标准 OpenSSH 入站规则限制为「专用网络 · 本地子网」。这可能影响来自其他网络的 SSH 连接。不会新增规则、打开被禁用的规则或改变网络类型。\n\n若规则由管理员定制，向导将停止。取消后，已有规则保持原状。"
            }
            Self::Manual => {
                "本机 sshd 被禁用。将其改为手动启动。不会选择随系统自动运行。下一步才会询问是否启动。"
            }
            Self::Start => {
                "启动本机 Windows OpenSSH 服务。可通过系统验证的账号将能登录。退出远控 MCP 后服务仍可运行，可以在这里单独停止。\n\n此步骤不创建账号，不写入登录密钥，也不改变已有账号权限。"
            }
            Self::Verify => {
                "只在本机检查 sshd 以及回环地址的 SSH 协议响应。不会登录、不发送账号资料，也不能据此判断另一台电脑是否可达。"
            }
            Self::Stop => {
                "停止本机 Windows OpenSSH 服务。可能影响其他人正在使用的 SSH 连接。将保留已安装的组件、登录设置和防火墙规则。"
            }
        }
    }
    pub fn prompt(self, n: usize) -> String {
        let admin = if self == Self::Verify {
            ""
        } else {
            "\n\nWindows 可能还会要求管理员确认。"
        };
        format!(
            "第 {n} 步  ·  {}\n\n{}{admin}\n\n同意执行这一步吗？已完成的步骤不会因取消后续步骤而撤销。",
            self.title(),
            self.explanation()
        )
    }
    fn command(self) -> Option<(&'static str, &'static str)> {
        match self {
            Self::InstallServer => Some((
                "dism.exe",
                "/Online /Add-Capability /CapabilityName:OpenSSH.Server~~~~0.0.1.0 /NoRestart",
            )),
            Self::InstallClient => Some((
                "dism.exe",
                "/Online /Add-Capability /CapabilityName:OpenSSH.Client~~~~0.0.1.0 /NoRestart",
            )),
            Self::Restrict => Some((r"WindowsPowerShell\v1.0\powershell.exe", RULE)),
            Self::Manual => Some(("sc.exe", "config sshd start= demand")),
            Self::Start => Some(("sc.exe", "start sshd")),
            Self::Stop => Some(("sc.exe", "stop sshd")),
            Self::Verify => None,
        }
    }
}

pub fn first(state: Service) -> Result<Step, String> {
    match state {
        Service::Missing | Service::Unregistered => Ok(Step::InstallServer),
        Service::Disabled | Service::Stopped => Ok(Step::Restrict),
        Service::Running => Ok(Step::Verify),
        Service::Changing => Err("服务正在切换，请稍后重新检查。".into()),
        Service::Unknown => Err("无法核对本机服务，未修改任何设置。".into()),
    }
}
pub(crate) fn following(previous: Step, state: Service, client: bool) -> Result<Progress, String> {
    use Step::*;
    let stage = match (previous, state) {
        (InstallServer, Service::Stopped | Service::Disabled | Service::Running) => {
            Progress::Next(Restrict)
        }
        (InstallServer, _) => {
            return Err("安装后未发现可用的 sshd 服务。请检查 Windows 更新或重启后重试。".into());
        }
        (Restrict, Service::Disabled) => Progress::Next(Manual),
        (Restrict | Manual, Service::Stopped) => Progress::Next(Start),
        (Restrict | Start | Manual, Service::Running) => Progress::Next(Verify),
        (Verify, Service::Running) => {
            Progress::Done("本机 SSH 协议检查通过。远端登录需使用已授权的 Windows 账号。")
        }
        (Stop, Service::Stopped | Service::Disabled) => {
            Progress::Done("OpenSSH 服务已停止，已保留安装组件。")
        }
        (InstallClient, _) if client => Progress::Done("已确认 Windows SSH 与 SFTP 客户端可用。"),
        (InstallClient, _) => {
            return Err("尚未检测到 SSH 与 SFTP 客户端，请重启系统后重新检查。".into());
        }
        _ => {
            return Err(format!(
                "{}后检测到「{}」，未继续执行。",
                previous.title(),
                state.summary()
            ));
        }
    };
    Ok(stage)
}
fn exit_status(step: Step, code: u32) -> Result<(), String> {
    if code == 0 {
        return Ok(());
    }
    if step == Step::Restrict {
        return Err(match code {
            41 => "没有找到唯一的本机标准 SSH 规则，未新增入站规则。".into(),
            42 => "标准 SSH 规则未启用或不是入站允许规则，已停止。".into(),
            43 | 44 => "SSH 规则已有自定义端口、网络或来源设置，已保留。".into(),
            45 => "未能确认实际生效的专用网络和本地子网限制，已停止。".into(),
            _ => format!("无法核对或限制标准 SSH 规则，已停止。系统代码 {code:#010X}。"),
        });
    }
    Err(match code {
        3010 | 1641 => "Windows 要求重启才能完成安装。请重启后再次打开向导。".into(),
        0x800f0954 | 0x800f081f | 0x800f0906 | 0x8024402c => {
            "Windows 更新源不可用或策略限制了按需组件，请联系管理员。".into()
        }
        5 | 740 => "Windows 未授予所需的管理员权限。".into(),
        _ => format!(
            "{}未完成。系统代码 {code:#010X}，未执行后续步骤。",
            step.title()
        ),
    })
}
/// 不提权整个 GUI。仅运行绝对系统路径下的固定命令，显示原生 UAC，等待实际退出码。
fn elevate(step: Step) -> Result<(), String> {
    let (program, args) = step.command().ok_or("没有需要执行的系统操作。")?;
    let system = system::system_dir()?;
    let file = system.join(program);
    if !file.is_file() {
        return Err("找不到 Windows 系统组件。".into());
    }
    let (name, params, dir) = (wide(file), wide(args), wide(system));
    // SAFETY: 仅使用系统目录与编译时参数。ShellExecuteExW 同步复制所有字符串。句柄恰好释放一次。
    unsafe {
        if CoInitializeEx(null(), COINIT_APARTMENTTHREADED as u32) < 0 {
            return Err("无法初始化 Windows 权限确认。".into());
        }
        let mut info = SHELLEXECUTEINFOW {
            cbSize: size_of::<SHELLEXECUTEINFOW>() as u32,
            fMask: SEE_MASK_NOASYNC | SEE_MASK_NOCLOSEPROCESS,
            lpVerb: w!("runas"),
            lpFile: name.as_ptr(),
            lpParameters: params.as_ptr(),
            lpDirectory: dir.as_ptr(),
            nShow: SW_SHOWNORMAL,
            ..Default::default()
        };
        let launched = ShellExecuteExW(&mut info);
        let error = GetLastError();
        CoUninitialize();
        if launched == 0 || info.hProcess.is_null() {
            return Err(if error == ERROR_CANCELLED {
                "已取消 Windows 管理员确认，未执行后续步骤。".into()
            } else {
                format!("Windows 未能启动此步骤，系统代码 {error}。")
            });
        }
        let wait = WaitForSingleObject(info.hProcess, 15 * 60 * 1000);
        let mut code = 0;
        let ready = wait == WAIT_OBJECT_0 && GetExitCodeProcess(info.hProcess, &mut code) != 0;
        CloseHandle(info.hProcess);
        if !ready {
            return Err("未取得操作结果。系统步骤可能仍在运行，请等待完成后重新检查。".into());
        }
        exit_status(step, code)
    }
}
fn banner(mut stream: TcpStream) -> bool {
    let _ = stream.set_read_timeout(Some(Duration::from_millis(1400)));
    let mut line = [0u8; 255];
    let deadline = Instant::now() + Duration::from_millis(1500);
    for n in 0..line.len() {
        if Instant::now() > deadline || stream.read_exact(&mut line[n..=n]).is_err() {
            return false;
        }
        if line[n] == b'\n' {
            return n > 8 && line.starts_with(b"SSH-2.0-");
        }
    }
    false
}
fn verify() -> Result<(), String> {
    let address = SocketAddr::from((Ipv4Addr::LOCALHOST, 22));
    for _ in 0..5 {
        if let Ok(tcp) = TcpStream::connect_timeout(&address, Duration::from_millis(600))
            && banner(tcp)
        {
            return Ok(());
        }
        thread::sleep(Duration::from_millis(350))
    }
    Err("本机 22 端口没有 SSH 响应。使用自定义监听地址或端口时，请按实际配置验证。".into())
}

pub fn execute(step: Step) -> Result<Progress, String> {
    let before = system::service();
    let valid = match step {
        Step::InstallServer => matches!(before, Service::Missing | Service::Unregistered),
        Step::InstallClient => !system::client_ready(),
        Step::Restrict => matches!(
            before,
            Service::Stopped | Service::Disabled | Service::Running
        ),
        Step::Manual => before == Service::Disabled,
        Step::Start => before == Service::Stopped,
        Step::Verify | Step::Stop => before == Service::Running,
    };
    if !valid {
        return Err("组件状态已变化，已停止向导。请重新检查。".into());
    }
    if !matches!(
        step,
        Step::InstallServer | Step::InstallClient | Step::Verify
    ) && !system::builtin_server()
    {
        return Err("不是 Windows 内置的标准 sshd 服务，或无法核实其路径。未修改。".into());
    }
    if step == Step::Verify {
        verify()?
    } else {
        elevate(step)?
    }
    let end = Instant::now() + Duration::from_secs(12);
    let mut state = system::service();
    while Instant::now() < end
        && (state == Service::Changing
            || (step == Step::Start && state == Service::Stopped)
            || (step == Step::Stop && state == Service::Running))
    {
        thread::sleep(Duration::from_millis(200));
        state = system::service()
    }
    following(step, state, system::client_ready())
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn installed_partial_disabled_and_absent() {
        use Progress::*;
        use Step::*;
        assert_eq!(first(Service::Missing).unwrap(), InstallServer);
        assert_eq!(first(Service::Running).unwrap(), Verify);
        assert!(first(Service::Unknown).is_err() && first(Service::Changing).is_err());
        assert_eq!(
            following(InstallServer, Service::Stopped, true).unwrap(),
            Next(Restrict)
        );
        assert_eq!(
            following(Restrict, Service::Disabled, false).unwrap(),
            Next(Manual)
        );
        assert_eq!(
            following(Manual, Service::Stopped, true).unwrap(),
            Next(Start)
        );
        assert_eq!(
            following(Start, Service::Running, true).unwrap(),
            Next(Verify)
        );
        assert!(matches!(
            following(Verify, Service::Running, true).unwrap(),
            Done(_)
        ));
        assert!(following(InstallServer, Service::Unregistered, true).is_err());
        assert!(following(InstallClient, Service::Running, false).is_err());
        assert!(following(Start, Service::Changing, false).is_err());
        assert!(following(Stop, Service::Stopped, true).is_ok());
    }
    #[test]
    fn only_fixed_system_steps_and_checked_status() {
        use Step::*;
        for s in [
            InstallServer,
            InstallClient,
            Manual,
            Start,
            Stop,
            Restrict,
            Verify,
        ] {
            assert!(s.prompt(2).contains("同意执行这一步"));
            if let Some((program, args)) = s.command() {
                assert!(!program.contains(".."));
                assert!(system::system_dir().unwrap().join(program).is_file());
                for marker in [
                    "noexit",
                    "bypass",
                    "authorized_keys",
                    "-enabled true",
                    "user add",
                    "start= auto",
                    "new-netfirewallrule",
                ] {
                    assert!(!args.to_ascii_lowercase().contains(marker))
                }
            }
            assert!(exit_status(s, 5).is_err());
            assert!(exit_status(s, 0).is_ok());
        }
        assert!(RULE.contains("LocalSubnet") && RULE.contains("-Profile Private"));
        assert!(
            exit_status(InstallServer, 3010)
                .unwrap_err()
                .contains("重启")
        );
        assert!(exit_status(Restrict, 44).unwrap_err().contains("保留"));
        assert!(exit_status(InstallServer, 0x800f0954).is_err());
    }
    #[test]
    fn protocol_banner_never_logs_in() {
        use std::io::Write;
        use std::net::TcpListener;
        for (response, valid) in [
            ("SSH-2.0-fixture\r\n", true),
            ("HTTP/1.1", false),
            ("", false),
        ] {
            let server = TcpListener::bind((Ipv4Addr::LOCALHOST, 0)).unwrap();
            let stream = TcpStream::connect(server.local_addr().unwrap()).unwrap();
            let (mut peer, _) = server.accept().unwrap();
            peer.write_all(response.as_bytes()).unwrap();
            peer.shutdown(std::net::Shutdown::Write).unwrap();
            assert_eq!(banner(stream), valid);
            let mut buf = [0; 1];
            assert_eq!(peer.read(&mut buf).unwrap(), 0)
        }
    }
}

#[cfg(test)]
mod simulation {
    use super::*;
    use std::{
        os::windows::process::CommandExt,
        process::{Command, Stdio},
    };
    use windows_sys::Win32::System::Threading::CREATE_NO_WINDOW;

    // 以当前用户运行 Windows PowerShell 5.1。仅执行内存中的测试函数，没有真实 NetSecurity 调用。
    fn simulate(case: &str) -> i32 {
        let (_, body) = RULE.split_once("try { Import-Module ").unwrap();
        let (_, steps) = body.split_once("; ").unwrap();
        let steps = steps
            .strip_suffix('"')
            .unwrap()
            .replace("NetSecurity\\", "Fixture-");
        assert!(!steps.contains("NetSecurity") && !steps.contains("Import-Module"));
        let script = format!(
            r#"
$ErrorActionPreference='Stop'
$PSModuleAutoLoadingPreference='None'
$case='{case}'
$script:rule=@{{Enabled='True';Direction='Inbound';Action='Allow';Profile='Any'}}
$script:source='Any'
$script:fixturePort='22'
switch($case){{
  'disabled' {{$script:rule.Enabled='False'}}
  'other' {{$script:rule.Profile='Domain'}}
  {{$_ -in @('restricted','blocked','duplicate','remapped')}} {{$script:rule.Profile='Private'; $script:source='LocalSubnet'}}
  'port' {{$script:fixturePort='2222'}}
  'single' {{$script:source='192.168.1.7'}}
}}
function Fixture-Get-NetFirewallRule {{
    param($Name,$PolicyStore,$ErrorAction)
    if($Name -ne 'OpenSSH-Server-In-TCP'){{throw 'name'}}
    if($PolicyStore -eq 'ActiveStore'){{
        if($case -eq 'blocked'){{$script:rule.Action='Block'}}
        if($case -eq 'duplicate'){{[pscustomobject]$script:rule}}
        if($case -eq 'remapped'){{$script:fixturePort='2200'}}
    }}
    if($case -ne 'missing'){{[pscustomobject]$script:rule}}
}}
function Fixture-Get-NetFirewallPortFilter {{
    process{{[pscustomobject]@{{Protocol='TCP';LocalPort=$script:fixturePort}}}}
}}
function Fixture-Get-NetFirewallAddressFilter {{
    process{{[pscustomobject]@{{RemoteAddress=$script:source}}}}
}}
function Fixture-Set-NetFirewallRule {{
    param($Name,$PolicyStore,$Profile,$RemoteAddress,$ErrorAction)
    if($case -notin @('standard','overridden') -or $Profile -ne 'Private' -or $RemoteAddress -ne 'LocalSubnet' -or $Name -ne 'OpenSSH-Server-In-TCP'){{throw 'write'}}
    if($case -eq 'standard'){{$script:rule.Profile=$Profile;$script:source=$RemoteAddress}}
}}
try {{ {steps}"#
        );
        let out = Command::new(crate::powershell::executable().unwrap())
            .args([
                "-NoProfile",
                "-NoLogo",
                "-NonInteractive",
                "-Command",
                &script,
            ])
            .creation_flags(CREATE_NO_WINDOW)
            .stdin(Stdio::null())
            .output()
            .unwrap();
        out.status.code().unwrap()
    }
    #[test]
    fn firewall_logic_only_narrows_the_windows_default() {
        for (case, expected) in [
            ("standard", 0),
            ("restricted", 0),
            ("missing", 41),
            ("disabled", 42),
            ("port", 43),
            ("other", 44),
            ("single", 44),
            ("overridden", 45),
            ("blocked", 45),
            ("duplicate", 45),
            ("remapped", 45),
        ] {
            assert_eq!(simulate(case), expected, "{case}")
        }
    }
}
