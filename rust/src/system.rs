//! 主机身份与账号登录独立。仅主控端本机能在明确确认后追加当前用户的主机信任。
#[path = "system/host_key.rs"]
pub(crate) mod host_key;
pub use host_key::HostKey;
#[path = "system/trust.rs"]
pub(crate) mod trust;
use serde_json::{Value, json};
use std::{
    io::{Read, Write},
    net::Ipv4Addr,
    os::windows::process::CommandExt,
    path::{Path, PathBuf},
    process::{Command, Stdio},
    ptr::null,
    thread,
    time::{Duration, Instant},
};
use windows_sys::{
    Win32::{
        Foundation::{ERROR_SERVICE_DOES_NOT_EXIST, GetLastError},
        System::{
            Services::*, SystemInformation::GetSystemDirectoryW, Threading::CREATE_NO_WINDOW,
            WindowsProgramming::GetComputerNameW,
        },
    },
    core::w,
};

pub fn system_dir() -> Result<PathBuf, String> {
    let mut buf = [0u16; 32768];
    // SAFETY: 缓冲区实际长度按 UTF-16 单元传入，失败和截断均不使用。
    let n = unsafe { GetSystemDirectoryW(buf.as_mut_ptr(), buf.len() as u32) } as usize;
    if n == 0 || n >= buf.len() {
        return Err("无法定位 Windows 系统目录。".into());
    }
    Ok(PathBuf::from(String::from_utf16_lossy(&buf[..n])))
}

pub fn computer_name() -> Result<String, String> {
    let mut buf = [0u16; 256];
    let mut n = buf.len() as u32;
    // SAFETY: n 是可写长度，只有成功时才使用返回的字符。
    if unsafe { GetComputerNameW(buf.as_mut_ptr(), &mut n) } == 0 {
        return Err("无法读取已授权的本机名称。".into());
    }
    Ok(String::from_utf16_lossy(&buf[..n as usize]))
}

#[derive(Debug, PartialEq, Eq, Clone, Copy)]
pub enum Service {
    Missing,
    Unregistered,
    Stopped,
    Disabled,
    Changing,
    Running,
    Unknown,
}
impl Service {
    pub fn summary(self) -> &'static str {
        match self {
            Self::Missing => "未安装 OpenSSH 服务器",
            Self::Unregistered => "已找到程序，未注册 sshd 服务",
            Self::Stopped => "OpenSSH 服务已停止",
            Self::Disabled => "OpenSSH 服务已禁用",
            Self::Changing => "OpenSSH 服务正在切换状态",
            Self::Running => "OpenSSH 服务正在运行",
            Self::Unknown => "无法确认 OpenSSH 服务状态",
        }
    }
    pub fn hint(self) -> &'static str {
        match self {
            Self::Missing => "Windows 安装服务器时通常会添加入站防火墙规则。",
            Self::Unregistered => "在 Windows 可选功能中检查 OpenSSH 服务器安装状态。",
            Self::Stopped | Self::Disabled => "分步配置会检查入站限制，再询问是否启动服务。",
            Self::Changing => "状态变化后将自动刷新。",
            Self::Running => "仅本机可以调整服务和入站范围。请确认当前网络为专用网络。",
            Self::Unknown => "请联系管理员检查服务。文档协作仍可单独使用。",
        }
    }
    pub fn optional_features(self) -> bool {
        matches!(self, Self::Missing | Self::Unregistered)
    }
    pub fn settings_label(self) -> &'static str {
        if self.optional_features() {
            "可选功能"
        } else {
            "系统服务"
        }
    }
}

struct ServiceHandle(SC_HANDLE);
impl Drop for ServiceHandle {
    fn drop(&mut self) {
        // SAFETY: 非空唯一所有权，由服务管理器返回。
        unsafe {
            CloseServiceHandle(self.0);
        }
    }
}
pub fn service() -> Service {
    // SAFETY: 仅查询本机的 sshd 状态，不申请启动、控制或更改配置的权限。
    unsafe {
        let m = OpenSCManagerW(null(), null(), SC_MANAGER_CONNECT);
        if m.is_null() {
            return Service::Unknown;
        }
        let manager = ServiceHandle(m);
        let raw = OpenServiceW(manager.0, w!("sshd"), SERVICE_QUERY_STATUS);
        if raw.is_null() {
            return if GetLastError() == ERROR_SERVICE_DOES_NOT_EXIST {
                match system_dir().map(|dir| dir.join("OpenSSH").join("sshd.exe").try_exists()) {
                    Ok(Ok(true)) => Service::Unregistered,
                    Ok(Ok(false)) => Service::Missing,
                    _ => Service::Unknown,
                }
            } else {
                Service::Unknown
            };
        }
        let s = ServiceHandle(raw);
        let mut status = SERVICE_STATUS::default();
        if QueryServiceStatus(s.0, &mut status) == 0 {
            return Service::Unknown;
        }
        match status.dwCurrentState {
            SERVICE_RUNNING => Service::Running,
            SERVICE_STOPPED => {
                let read = OpenServiceW(manager.0, w!("sshd"), SERVICE_QUERY_CONFIG);
                if !read.is_null() {
                    let read = ServiceHandle(read);
                    let mut cfg = [0usize; 1024];
                    let mut n = 0;
                    let ptr = cfg.as_mut_ptr().cast::<QUERY_SERVICE_CONFIGW>();
                    if QueryServiceConfigW(read.0, ptr, std::mem::size_of_val(&cfg) as u32, &mut n)
                        != 0
                        && (*ptr).dwStartType == SERVICE_DISABLED
                    {
                        return Service::Disabled;
                    }
                }
                Service::Stopped
            }
            SERVICE_START_PENDING
            | SERVICE_STOP_PENDING
            | SERVICE_PAUSE_PENDING
            | SERVICE_CONTINUE_PENDING => Service::Changing,
            _ => Service::Unknown,
        }
    }
}

/// 防止把对 Windows 内置组件的同意用于另一个注册为 sshd 的第三方服务。
pub fn builtin_server() -> bool {
    let Ok(dir) = system_dir() else { return false };
    let expected = dir.join("OpenSSH").join("sshd.exe");
    if !expected.is_file() {
        return false;
    }
    // SAFETY: 只查询 SC 管理器。字符串位置和终止符都限定在 QueryServiceConfigW 的输出内。
    unsafe {
        let raw = OpenSCManagerW(null(), null(), SC_MANAGER_CONNECT);
        if raw.is_null() {
            return false;
        }
        let manager = ServiceHandle(raw);
        let raw = OpenServiceW(manager.0, w!("sshd"), SERVICE_QUERY_CONFIG);
        if raw.is_null() {
            return false;
        }
        let service = ServiceHandle(raw);
        let mut buf = [0usize; 1024];
        let mut needed = 0;
        let ptr = buf.as_mut_ptr().cast::<QUERY_SERVICE_CONFIGW>();
        let bytes = std::mem::size_of_val(&buf);
        if QueryServiceConfigW(service.0, ptr, bytes as u32, &mut needed) == 0 {
            return false;
        }
        let path = (*ptr).lpBinaryPathName;
        let start = ptr as usize;
        if (path as usize) < start
            || path as usize >= start + bytes
            || !(path as usize).is_multiple_of(2)
        {
            return false;
        }
        let text = std::slice::from_raw_parts(path, (start + bytes - path as usize) / 2);
        let Some(end) = text.iter().position(|&c| c == 0) else {
            return false;
        };
        let Ok(full) = String::from_utf16(&text[..end]) else {
            return false;
        };
        let name = full.trim().trim_matches('"');
        name.eq_ignore_ascii_case(&expected.to_string_lossy())
            || name.eq_ignore_ascii_case(r"%SystemRoot%\System32\OpenSSH\sshd.exe")
    }
}

/// 在本机查看或被控端同意系统账号配对后，列出默认位置的公开主机指纹。不读取私钥或写入任何信任记录。
pub fn public_host_keys() -> Result<Vec<String>, String> {
    Ok(host_identities()?
        .into_iter()
        .map(|k| k.label().to_string())
        .collect())
}

pub fn host_identities() -> Result<Vec<HostKey>, String> {
    use std::{
        os::windows::fs::{MetadataExt, OpenOptionsExt},
        ptr::null_mut,
    };
    use windows_sys::Win32::{
        Storage::FileSystem::{FILE_ATTRIBUTE_REPARSE_POINT, FILE_FLAG_OPEN_REPARSE_POINT},
        UI::Shell::{CSIDL_COMMON_APPDATA, SHGetFolderPathW},
    };
    let mut wide = [0u16; 260];
    // SAFETY: 系统要求 MAX_PATH 个可写 UTF-16 单元，未使用环境变量拼接绝对路径。
    if unsafe {
        SHGetFolderPathW(
            null_mut(),
            CSIDL_COMMON_APPDATA as i32,
            null_mut(),
            0,
            wide.as_mut_ptr(),
        )
    } != 0
    {
        return Err("无法确认本机公共数据目录。".into());
    }
    let end = wide.iter().position(|c| *c == 0).unwrap_or(0);
    let folder = PathBuf::from(String::from_utf16_lossy(&wide[..end])).join("ssh");
    if !folder.is_absolute()
        || folder.to_string_lossy().starts_with("\\\\")
        || !std::fs::symlink_metadata(&folder)
            .is_ok_and(|m| m.is_dir() && m.file_attributes() & FILE_ATTRIBUTE_REPARSE_POINT == 0)
    {
        return Err("Windows 的默认 SSH 目录不可用。".into());
    }
    let mut lines = vec![];
    for (filename, kind) in [
        ("ssh_host_ed25519_key.pub", "ssh-ed25519"),
        ("ssh_host_ecdsa_key.pub", "ecdsa-sha2-nistp256"),
        ("ssh_host_rsa_key.pub", "ssh-rsa"),
    ] {
        let Ok(input) = std::fs::OpenOptions::new()
            .read(true)
            .custom_flags(FILE_FLAG_OPEN_REPARSE_POINT)
            .open(folder.join(filename))
        else {
            continue;
        };
        if !input.metadata().is_ok_and(|m| {
            m.is_file()
                && m.len() < 16_384
                && m.file_attributes() & FILE_ATTRIBUTE_REPARSE_POINT == 0
        }) {
            continue;
        }
        let mut raw = String::new();
        if input.take(16_384).read_to_string(&mut raw).is_ok()
            && let Some(verified) = HostKey::from_file(&raw, kind)
        {
            lines.push(verified)
        }
    }
    if lines.is_empty() {
        return Err("未找到可用的默认主机公钥，请检查服务状态或自定义配置。".into());
    }
    Ok(lines)
}

pub fn public_host_summary() -> Result<String, String> {
    Ok(format!(
        "这是本机默认位置的公开 SSH 主机指纹。请在主控端分步验证时，逐字核对同一算法的完整指纹。\n\n{}\n\n不一致时请拒绝。这里不修改主机信任或账号授权。",
        public_host_keys()?.join("\n\n")
    ))
}

pub fn local_name() -> Result<String, String> {
    use windows_sys::Win32::System::WindowsProgramming::GetUserNameW;
    let mut data = [0u16; 257];
    let mut size = data.len() as u32;
    // SAFETY: GetUserNameW 成功时报告的长度包含末尾空字符。仅供主控端的同名账号确认使用。
    let ok = unsafe { GetUserNameW(data.as_mut_ptr(), &mut size) };
    let fail = "无法使用本机同名账号，请填写被控端已有的账号名。";
    if ok == 0 || !(2..=data.len() as u32).contains(&size) {
        return Err(fail.into());
    }
    let text = String::from_utf16(&data[..size as usize - 1]).map_err(|_| fail)?;
    let (name, _) = Account::fields(&text, "22").map_err(|_| fail)?;
    if name != text {
        return Err(fail.into());
    }
    Ok(text)
}

fn public_fingerprint(raw: &str, expected: &str) -> Option<String> {
    use base64::{
        Engine,
        engine::general_purpose::{STANDARD, STANDARD_NO_PAD},
    };
    use sha2::{Digest, Sha256};
    let mut parts = raw.split_ascii_whitespace();
    if parts.next()? != expected {
        return None;
    }
    let bytes = STANDARD.decode(parts.next()?).ok()?;
    let n = u32::from_be_bytes(bytes.get(..4)?.try_into().ok()?) as usize;
    if n != expected.len() || bytes.get(4..4 + n)? != expected.as_bytes() || bytes.len() <= 8 + n {
        return None;
    }
    Some(format!(
        "SHA256:{}",
        STANDARD_NO_PAD.encode(Sha256::digest(bytes))
    ))
}

fn client_dir() -> Result<PathBuf, String> {
    let dir = system_dir()?.join("OpenSSH");
    if !["ssh.exe", "sftp.exe"]
        .iter()
        .all(|n| dir.join(n).is_file())
    {
        return Err("主控端缺少 Windows OpenSSH 客户端，请检查「可选功能」。".into());
    }
    Ok(dir)
}
pub fn client_ready() -> bool {
    client_dir().is_ok()
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Account {
    ip: Ipv4Addr,
    user: String,
    port: u16,
}

impl Account {
    pub fn fields<'a>(user: &'a str, port: &str) -> Result<(&'a str, u16), String> {
        let user = user.trim();
        if !(1..=64).contains(&user.chars().count())
            || !user
                .chars()
                .enumerate()
                .all(|(i, c)| c.is_alphanumeric() || c == '_' || (i > 0 && matches!(c, '-' | '.')))
        {
            return Err(
                "请填写被控电脑上的本地账号名，只能包含文字、数字、下划线、短横线和点。".into(),
            );
        }
        Ok((user, Self::port_number(port)?))
    }
    pub fn port_number(port: &str) -> Result<u16, String> {
        let port = port.trim();
        let valid = port.len() <= 5 && port.bytes().all(|b| b.is_ascii_digit());
        port.parse::<u16>()
            .ok()
            .filter(|p| valid && *p > 0)
            .ok_or_else(|| "端口范围为 1 至 65535。".into())
    }
    pub fn parse(ip: Ipv4Addr, user: &str, port: &str) -> Result<Self, String> {
        let (user, port) = Self::fields(user, port)?;
        Ok(Self {
            ip,
            user: user.into(),
            port,
        })
    }
    pub fn destination(&self) -> std::net::SocketAddrV4 {
        std::net::SocketAddrV4::new(self.ip, self.port)
    }
    pub fn endpoint(&self) -> String {
        self.destination().to_string()
    }
    pub fn username(&self) -> &str {
        &self.user
    }
    pub fn matches(&self, peer: Ipv4Addr) -> bool {
        self.ip == peer
    }
    pub fn context(&self) -> Value {
        json!({"host": self.ip, "user":self.user, "port":self.port,
               "transport":"Windows OpenSSH", "authentication":"existing public key",
               "known_hosts":"strict", "config":"none", "checks":["ssh_hostname","sftp_pwd"]})
    }
}
fn sense(err: &[u8], sftp: bool) -> String {
    let s = String::from_utf8_lossy(err).to_ascii_lowercase();
    if s.contains("identification has changed")
        || s.contains("host key has changed")
        || s.contains("key is revoked")
        || s.contains("revoked host key")
    {
        "主机密钥发生变化或被撤销。已停止，请与被控端管理员核对设备身份。"
    } else if s.contains("host key verification failed") || s.contains("host key is known") {
        "OpenSSH 未确认主机密钥。请由管理员独立核实主机身份后再试。"
    } else if s.contains("permission denied") || s.contains("authentication failed") {
        "公钥认证未通过，请核对远端账号和本机已有的密钥授权。"
    } else if s.contains("connection refused") || s.contains("timed out") || s.contains("no route")
    {
        "SSH 服务未响应，请核对被控端服务状态、网络和端口。"
    } else if sftp {
        "SFTP 目录验证失败，请检查该账号的文件传输权限。"
    } else {
        "SSH 主机名验证失败，请检查账号是否允许非交互式命令。"
    }
    .into()
}
fn drain(reader: impl Read + Send + 'static) -> thread::JoinHandle<Vec<u8>> {
    thread::spawn(move || {
        let mut out = Vec::new();
        let _ = reader.take(32768).read_to_end(&mut out);
        out
    })
}

fn probe(
    dir: &Path,
    acc: &Account,
    sftp: bool,
    cancelled: &impl Fn() -> bool,
) -> Result<(), String> {
    let ssh = dir.join("ssh.exe");
    let mut cmd = Command::new(if sftp {
        dir.join("sftp.exe")
    } else {
        ssh.clone()
    });
    cmd.current_dir(dir)
        .creation_flags(CREATE_NO_WINDOW)
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .args([
            "-F",
            "none",
            "-oBatchMode=yes",
            "-oConnectTimeout=6",
            "-oConnectionAttempts=1",
            "-oPreferredAuthentications=publickey",
            "-oStrictHostKeyChecking=yes",
            "-oUpdateHostKeys=no",
            "-oForwardAgent=no",
            "-oClearAllForwardings=yes",
        ])
        .arg(format!("-oUser={}", acc.user))
        .arg(format!("-oPort={}", acc.port));
    #[cfg(test)]
    if acc.ip.is_loopback() {
        test_identity(&mut cmd)?;
    }
    if sftp {
        cmd.arg("-S")
            .arg(ssh)
            .args(["-b", "-"])
            .arg(acc.ip.to_string());
    } else {
        cmd.arg("-T").arg(acc.ip.to_string()).arg("hostname");
    }
    if cancelled() {
        return Err("验证已取消。".into());
    }
    let mut child = cmd
        .spawn()
        .map_err(|_| "无法启动 Windows OpenSSH 客户端。")?;
    let output = drain(child.stdout.take().ok_or("无法读取系统输出。")?);
    let errors = drain(child.stderr.take().ok_or("无法读取系统消息。")?);
    if let Some(mut stdin) = child.stdin.take()
        && sftp
    {
        let _ = stdin.write_all(b"pwd\nquit\n");
    }
    let deadline = Instant::now() + Duration::from_secs(10);
    let ok = loop {
        match child.try_wait() {
            Ok(Some(status)) => break status.success(),
            Ok(None) if !cancelled() && Instant::now() < deadline => {
                thread::sleep(Duration::from_millis(40))
            }
            _ => {
                let _ = child.kill();
                let _ = child.wait();
                return Err(if cancelled() {
                    "验证已取消。"
                } else {
                    "系统验证超时，请检查 SSH 服务。"
                }
                .to_string());
            }
        }
    };
    let data = output.join().unwrap_or_default();
    let err = errors.join().unwrap_or_default();
    if ok
        && data
            .split(|b| *b == b'\n')
            .any(|l| !l.trim_ascii().is_empty() && !l.trim_ascii().starts_with(b"sftp>"))
    {
        Ok(())
    } else {
        Err(sense(&err, sftp))
    }
}

/// 严格使用已有授权。两个步骤都只做各自的固定只读检查。
pub fn verify_one(
    account: &Account,
    sftp: bool,
    cancelled: impl Fn() -> bool,
) -> Result<(), String> {
    let dir = client_dir()?;
    probe(&dir, account, sftp, &cancelled)?;
    if cancelled() {
        return Err("验证已取消。".into());
    }
    Ok(())
}

#[cfg(test)]
pub fn verify(account: &Account, cancelled: impl Fn() -> bool) -> Result<(), String> {
    let dir = client_dir()?;
    for sftp in [false, true] {
        probe(&dir, account, sftp, &cancelled)?;
    }
    if cancelled() {
        return Err("验证已取消。".into());
    }
    Ok(())
}

// 仅测试构建可使用回环端的临时凭证，不接触真实 known_hosts、密钥或代理。
#[cfg(test)]
pub fn fixture_hosts() -> Result<PathBuf, String> {
    let folder = PathBuf::from(std::env::var_os("MCP_FIXTURE_DIR").ok_or("需要回环测试目录")?);
    let root = Path::new(env!("CARGO_MANIFEST_DIR"))
        .parent()
        .unwrap()
        .join("build/tmp");
    let real = folder.canonicalize().map_err(|_| "测试目录不可用")?;
    if real.parent()
        != Some(
            root.canonicalize()
                .map_err(|_| "测试根目录不可用")?
                .as_path(),
        )
        || !folder
            .file_name()
            .is_some_and(|s| s.to_string_lossy().starts_with("回环 SSH "))
    {
        return Err("禁止使用外部测试身份".into());
    }
    let profile = if std::env::var("MCP_FIXTURE_FIRST_TRUST").as_deref() == Ok("1") {
        folder.join(".ssh")
    } else {
        folder
    };
    Ok(profile.join("known_hosts"))
}

#[cfg(test)]
fn test_identity(cmd: &mut Command) -> Result<(), String> {
    let path = std::env::var("MCP_FIXTURE_DIR")
        .map_err(|_| "需要回环测试目录")?
        .replace('\\', "/");
    cmd.args([
        "-oIdentitiesOnly=yes",
        "-oIdentityAgent=none",
        "-oGlobalKnownHostsFile=none",
    ])
    .arg(format!("-oIdentityFile=\"{path}/identity\""))
    .arg(format!(
        "-oUserKnownHostsFile=\"{}\"",
        fixture_hosts()?.to_string_lossy().replace('\\', "/")
    ));
    Ok(())
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn host_fingerprint_only_reads_public_format() {
        use base64::{Engine, engine::general_purpose::STANDARD};
        let mut blob = vec![0, 0, 0, 11];
        blob.extend_from_slice(b"ssh-ed25519");
        blob.extend_from_slice(&[0, 0, 0, 32]);
        blob.extend_from_slice(&[7u8; 32]);
        let line = format!("ssh-ed25519 {} comment", STANDARD.encode(&blob));
        let fingerprint = public_fingerprint(&line, "ssh-ed25519").unwrap();
        assert_eq!(fingerprint.len(), 50);
        assert!(!fingerprint.contains("comment"));
        assert!(public_fingerprint(&line, "ssh-rsa").is_none());
        assert!(public_fingerprint("ssh-rsa Zm9v", "ssh-rsa").is_none());
        assert!(public_fingerprint("unrelated", "ssh-ed25519").is_none());
    }
    #[test]
    fn valid_account() {
        let ip = Ipv4Addr::new(192, 168, 2, 7);
        let ok = Account::parse(ip, " 张三-1 ", "22").unwrap();
        assert!(ok.matches(ip));
        assert_eq!(ok.context()["user"], "张三-1");
        for bad in [
            "",
            "-abc",
            ".aa",
            "a b",
            "q@host",
            "abc\u{0000}",
            "user/name",
            "a\nb",
        ] {
            assert!(Account::parse(ip, bad, "22").is_err());
        }
        for p in ["", "0", "-1", "１２", "65536", "1e2", "+22"] {
            assert!(Account::parse(ip, "a", p).is_err());
        }
    }
    #[test]
    fn messages_do_not_expose_stderr() {
        assert!(sense(b"Host key verification failed. secret", false).contains("主机密钥"));
        assert!(!sense(b"Permission denied: secret", false).contains("secret"));
        for message in [
            "WARNING: REMOTE HOST IDENTIFICATION HAS CHANGED!",
            "Host key has changed",
            "WARNING: REVOKED HOST KEY DETECTED! key is revoked",
        ] {
            assert!(sense(message.as_bytes(), false).contains("变化或被撤销"));
        }
        assert!(sense(b"no such directory: secret", true).contains("SFTP"));
        assert!(!sense(b"no such directory: secret", true).contains("secret"));
    }
    #[test]
    fn service_settings() {
        for item in [Service::Missing, Service::Unregistered] {
            assert!(item.optional_features());
        }
        for item in [
            Service::Running,
            Service::Stopped,
            Service::Disabled,
            Service::Changing,
            Service::Unknown,
        ] {
            assert!(!item.optional_features());
        }
    }
    #[test]
    fn system_apis() {
        assert!(system_dir().unwrap().is_absolute());
        assert!(!computer_name().unwrap().is_empty());
        assert!(!service().summary().is_empty());
    }
    #[test]
    #[ignore = "只由临时回环测试启动"]
    fn isolated_windows_openssh() {
        let port = std::env::var("MCP_FIXTURE_PORT").unwrap();
        let account = Account::parse(Ipv4Addr::LOCALHOST, "fixture", &port).unwrap();
        verify(&account, || false).unwrap();
        assert!(verify(&account, || true).is_err());
    }
}
