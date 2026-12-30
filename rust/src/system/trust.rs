//! 只查询本机默认信任文件。只允许在主控用户明确核对后为没有记录的地址登记一次。
#[path = "trust/enroll.rs"]
mod enroll;
use super::{client_dir, drain, public_fingerprint};
pub(crate) use enroll::remember;
use std::net::SocketAddrV4;
use std::{
    fs, io,
    os::windows::{fs::MetadataExt, process::CommandExt},
    path::{Path, PathBuf},
    process::{Command, Stdio},
    thread,
    time::{Duration, Instant},
};
use windows_sys::Win32::{
    Storage::FileSystem::FILE_ATTRIBUTE_REPARSE_POINT, System::Threading::CREATE_NO_WINDOW,
};
const IO_ERROR: &str = "无法安全读取现有主机记录。请检查 Windows OpenSSH 和本机文件权限。";
pub(crate) const ABSENT: &str =
    "本机尚未找到此地址和端口的主机信任记录。请由管理员核实主机身份后再检查。";
const UNREADABLE: &str = "主机记录不完整或格式不受支持，已停止验证。";
const REVOKED: &str = "此地址有已撤销的主机密钥。请先由管理员核实。";
const TOO_MANY: &str = "此地址的主机记录过多。请先由管理员核对。";

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Existing {
    keys: Vec<String>,
    authorities: Vec<String>,
}
impl Existing {
    pub(crate) fn matches_one(&self, key: &crate::system::HostKey) -> bool {
        self.keys == [key.label()] && self.authorities.is_empty()
    }
    fn add(&mut self, lines: &[u8]) -> Result<(), String> {
        // 忽略其余主机、文件行号和注释。只保留可展示的标准指纹。
        if lines.len() >= 32768 {
            return Err(TOO_MANY.into());
        }
        let mut saw_record = false;
        for raw in lines.split(|b| *b == b'\n') {
            let raw = raw.trim_ascii();
            if raw.is_empty() || raw[0] == b'#' {
                continue;
            }
            let mut fields = raw
                .split(|c| c.is_ascii_whitespace())
                .filter(|w| !w.is_empty());
            let label = fields.next().ok_or(UNREADABLE)?;
            let dest = match label {
                b"@revoked" => return Err(REVOKED.into()),
                b"@cert-authority" => {
                    fields.next().ok_or(UNREADABLE)?;
                    &mut self.authorities
                }
                _ if label.starts_with(b"@") => return Err(UNREADABLE.into()),
                _ => &mut self.keys,
            };
            let kind =
                std::str::from_utf8(fields.next().ok_or(UNREADABLE)?).map_err(|_| UNREADABLE)?;
            let friendly = match kind {
                "ssh-ed25519" => "ED25519",
                "ssh-rsa" => "RSA",
                "ecdsa-sha2-nistp256" => "ECDSA",
                "ecdsa-sha2-nistp384" => "ECDSA 384",
                "ecdsa-sha2-nistp521" => "ECDSA 521",
                _ => return Err(UNREADABLE.into()),
            };
            let key =
                std::str::from_utf8(fields.next().ok_or(UNREADABLE)?).map_err(|_| UNREADABLE)?;
            let fp = public_fingerprint(&format!("{kind} {key}"), kind).ok_or(UNREADABLE)?;
            saw_record = true;
            let item = format!("{friendly}\n{fp}");
            if !dest.contains(&item) {
                dest.push(item)
            }
            if self.keys.len() + self.authorities.len() > 5 {
                return Err(TOO_MANY.into());
            }
        }
        // ssh-keygen 返回匹配成功却没有可读记录时，不能进入首次信任流程。
        if !saw_record {
            return Err(UNREADABLE.into());
        }
        Ok(())
    }
    pub fn prompt(&self) -> String {
        let mut blocks = Vec::new();
        if !self.keys.is_empty() {
            blocks.push(format!(
                "请对照被控端「核对 SSH 指纹」，确认以下已保存的同类型主机指纹完整一致。\n\n{}",
                self.keys.join("\n\n")
            ));
        }
        if !self.authorities.is_empty() {
            blocks.push(format!(
                "以下是本机已有的证书机构指纹，须向组织管理员核对。它与服务器自身的指纹不同。\n\n{}",
                self.authorities.join("\n\n")
            ));
        }
        blocks.join("\n\n")
    }
    fn finish(mut self) -> Result<Self, String> {
        if self.keys.is_empty() && self.authorities.is_empty() {
            return Err(ABSENT.into());
        }
        self.keys.sort();
        self.authorities.sort();
        Ok(self)
    }
    #[cfg(test)]
    pub fn demo() -> Self {
        Self {
            keys: vec!["ED25519\nSHA256:gNSIRW+2Iyiuvsdp/bgjy38bvWHw6wQm3tuoXrl3WjQ".into()],
            authorities: vec![],
        }
    }
}

#[cfg(not(test))]
fn paths() -> Result<Vec<PathBuf>, String> {
    use std::ptr::null_mut;
    use windows_sys::Win32::UI::Shell::{CSIDL_COMMON_APPDATA, CSIDL_PROFILE, SHGetFolderPathW};
    fn known_folder(id: i32) -> Result<PathBuf, String> {
        let mut buf = [0u16; 260];
        // SAFETY: 系统写入 MAX_PATH 大小的本地路径。拒绝相对路径和网络共享。
        if unsafe { SHGetFolderPathW(null_mut(), id, null_mut(), 0, buf.as_mut_ptr()) } != 0 {
            return Err(IO_ERROR.into());
        }
        let n = buf.iter().position(|c| *c == 0).ok_or(IO_ERROR)?;
        let p = PathBuf::from(String::from_utf16(&buf[..n]).map_err(|_| IO_ERROR)?);
        if !p.is_absolute() || p.to_string_lossy().starts_with("\\\\") {
            return Err(IO_ERROR.into());
        }
        Ok(p)
    }
    let user = known_folder(CSIDL_PROFILE as i32)?.join(".ssh");
    let common = known_folder(CSIDL_COMMON_APPDATA as i32)?.join("ssh");
    Ok(vec![
        user.join("known_hosts"),
        user.join("known_hosts2"),
        common.join("ssh_known_hosts"),
        common.join("ssh_known_hosts2"),
    ])
}

#[cfg(test)]
fn paths() -> Result<Vec<PathBuf>, String> {
    // 单元测试永远无法走入真实用户的路径。
    Ok(vec![super::fixture_hosts().map_err(|_| ABSENT)?])
}

fn available(path: &Path) -> Result<bool, String> {
    let mut check = PathBuf::new();
    for part in path.components() {
        check.push(part);
        if !matches!(part, std::path::Component::Normal(_)) {
            continue;
        }
        let meta = match fs::symlink_metadata(&check) {
            Ok(info) => info,
            Err(e) if e.kind() == io::ErrorKind::NotFound => return Ok(false),
            Err(_) => return Err(IO_ERROR.into()),
        };
        if meta.file_attributes() & FILE_ATTRIBUTE_REPARSE_POINT != 0 {
            return Err(IO_ERROR.into());
        }
        if check == path && (!meta.is_file() || meta.len() > 16 * 1024 * 1024) {
            return Err(IO_ERROR.into());
        }
    }
    Ok(true)
}
fn query(
    target: &str,
    file: &Path,
    records: &mut Existing,
    cancelled: &dyn Fn() -> bool,
) -> Result<(), String> {
    if cancelled() {
        return Err("已取消主机检查。".into());
    }
    if !available(file)? {
        return Ok(());
    }
    let dir = client_dir()?;
    let tool = dir.join("ssh-keygen.exe");
    if !tool.is_file() {
        return Err("缺少 Windows 的主机指纹查询工具。".into());
    }
    // -F 是对本机已有主机条目的只读查找。搜索参数只取自已配对的 IPv4 和校验过的端口。
    let mut child = Command::new(tool)
        .current_dir(dir)
        .creation_flags(CREATE_NO_WINDOW)
        .args(["-F", target, "-f"])
        .arg(file)
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .map_err(|_| IO_ERROR)?;
    let reader = drain(child.stdout.take().ok_or(IO_ERROR)?);
    let errors = drain(child.stderr.take().ok_or(IO_ERROR)?);
    let deadline = Instant::now() + Duration::from_secs(4);
    let exit = loop {
        match child.try_wait() {
            Ok(Some(status)) => break status.code(),
            Ok(None) if !cancelled() && Instant::now() < deadline => {
                thread::sleep(Duration::from_millis(30))
            }
            _ => {
                let _ = child.kill();
                let _ = child.wait();
                return Err("主机记录查询已取消或超时。".into());
            }
        }
    };
    let data = reader.join().map_err(|_| IO_ERROR)?;
    if !errors.join().map_err(|_| IO_ERROR)?.is_empty() {
        return Err(IO_ERROR.into());
    }
    match exit {
        Some(0) => records.add(&data),
        Some(1) if data.is_empty() => Ok(()),
        _ => Err(IO_ERROR.into()),
    }
}

fn target(endpoint: &SocketAddrV4) -> String {
    if endpoint.port() == 22 {
        endpoint.ip().to_string()
    } else {
        format!("[{}]:{}", endpoint.ip(), endpoint.port())
    }
}
fn inspect(
    endpoint: &SocketAddrV4,
    files: &[PathBuf],
    cancelled: &dyn Fn() -> bool,
) -> Result<Option<Existing>, String> {
    let target = target(endpoint);
    let mut records = Existing::default();
    for file in files {
        query(&target, file, &mut records, cancelled)?;
    }
    if records.keys.is_empty() && records.authorities.is_empty() {
        Ok(None)
    } else {
        records.finish().map(Some)
    }
}

#[cfg(test)]
fn lookup(
    endpoint: &SocketAddrV4,
    files: Vec<PathBuf>,
    cancelled: &dyn Fn() -> bool,
) -> Result<Existing, String> {
    inspect(endpoint, &files, cancelled)?.ok_or_else(|| ABSENT.to_owned())
}
pub fn initial(
    endpoint: &SocketAddrV4,
    cancelled: &dyn Fn() -> bool,
) -> Result<Option<Existing>, String> {
    inspect(endpoint, &paths()?, cancelled)
}
pub fn current(endpoint: &SocketAddrV4, cancelled: &dyn Fn() -> bool) -> Result<Existing, String> {
    initial(endpoint, cancelled)?.ok_or_else(|| ABSENT.to_owned())
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::net::Ipv4Addr;
    const PUBLIC: &str =
        "ssh-ed25519 AAAAC3NzaC1lZDI1NTE5AAAAIAcHBwcHBwcHBwcHBwcHBwcHBwcHBwcHBwcHBwcHBwcH";
    #[test]
    fn public_prints_deduplicate_and_distinguish_ca_and_revocation() {
        let mut list = Existing::default();
        assert!(list.clone().finish().is_err());
        let sample = format!("# ignored\n192.0.2.1 {PUBLIC} private-comment\n192.0.2.1 {PUBLIC}\n");
        list.add(sample.as_bytes()).unwrap();
        assert_eq!(list, Existing::demo());
        assert!(!list.prompt().contains("private-comment"));
        list.add(format!("@cert-authority 192.0.2.1 {PUBLIC}").as_bytes())
            .unwrap();
        assert!(list.prompt().contains("证书机构"));
        assert_eq!(
            list.add(format!("@revoked 192.0.2.1 {PUBLIC}").as_bytes())
                .unwrap_err(),
            REVOKED
        );
        for s in [
            "",
            "# Host 192.0.2.1 found: line 1",
            "@bad 192.0.2.1 junk",
            "192.0.2.1 ssh-ed25519 BAD",
            "192.0.2.1",
        ] {
            assert!(Existing::default().add(s.as_bytes()).is_err())
        }
        assert!(Existing::default().add(&vec![b' '; 32768]).is_err())
    }
    #[test]
    fn system_lookup_reads_only_the_selected_public_entry_and_never_modifies_it() {
        let d = std::env::temp_dir().join(format!(
            "本机主机记录-{}",
            crate::common::random_u64().unwrap()
        ));
        fs::create_dir(&d).unwrap();
        let f = d.join("known_hosts");
        let ip = Ipv4Addr::new(192, 0, 2, 1);
        let acct = |port: &str| SocketAddrV4::new(ip, port.parse().unwrap());
        let check = |port| lookup(&acct(port), vec![f.clone()], &|| false);
        assert_eq!(check("22").unwrap_err(), ABSENT);
        assert!(!f.exists());
        let content = format!("192.0.2.1 {PUBLIC} extra\n@revoked [192.0.2.1]:2222 {PUBLIC}\n");
        fs::write(&f, &content).unwrap();
        assert_eq!(check("22").unwrap(), Existing::demo());
        assert_eq!(check("2222").unwrap_err(), REVOKED);
        assert_eq!(check("2323").unwrap_err(), ABSENT);
        assert!(lookup(&acct("22"), vec![f.clone()], &|| true).is_err());
        assert_eq!(fs::read_to_string(&f).unwrap(), content);
        assert_eq!(fs::read_dir(&d).unwrap().count(), 1);
        fs::remove_file(f).unwrap();
        fs::remove_dir(d).unwrap();
    }
}
