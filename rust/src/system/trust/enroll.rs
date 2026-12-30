//! 在当前用户的 known_hosts 中登记首次信任。地址和端口由本机决定。
//! 只允许一个已核对的普通服务器公钥。禁止覆盖现有记录和修改系统级文件。
use super::{Existing, IO_ERROR, SocketAddrV4, inspect, paths, target};
use crate::{common::wide, system::HostKey};
use std::{
    fs::{self, File, OpenOptions},
    io::{self, Read, Seek, SeekFrom, Write},
    os::windows::{fs::OpenOptionsExt, io::AsRawHandle},
    path::{Component, Path, PathBuf},
};
use windows_sys::Win32::{Storage::FileSystem::*, System::WindowsProgramming::DRIVE_FIXED};

const CHANGED: &str = "此地址已有信任记录或文件刚刚发生变化。已停止登记，请重新核对。";
const CANCELED: &str = "主机登记已取消或超时。";
const UNAVAILABLE: &str = "当前用户的主机信任文件不可安全写入。请检查目录权限、链接或占用情况。";
const VERIFY_FAILED: &str = "已尝试保存主机记录，但未能复核。请重新检查主机信任，不要重复添加。";
const MAX: u64 = 16 * 1024 * 1024;

fn checked(file: &File, is_dir: bool) -> Result<(), String> {
    let mut info = BY_HANDLE_FILE_INFORMATION::default();
    // SAFETY: file 在调用期间持有有效句柄，info 是完整可写结构。
    if unsafe { GetFileInformationByHandle(file.as_raw_handle(), &mut info) } == 0
        || info.dwFileAttributes & (FILE_ATTRIBUTE_REPARSE_POINT | FILE_ATTRIBUTE_SYSTEM) != 0
        || (info.dwFileAttributes & FILE_ATTRIBUTE_DIRECTORY != 0) != is_dir
        || (!is_dir
            && (info.nNumberOfLinks != 1 || info.dwFileAttributes & FILE_ATTRIBUTE_READONLY != 0))
    {
        return Err(UNAVAILABLE.into());
    }
    Ok(())
}
fn protect_folders(file: &Path) -> Result<Vec<File>, String> {
    if file.file_name().and_then(|s| s.to_str()) != Some("known_hosts") {
        return Err(UNAVAILABLE.into());
    }
    let parent = file.parent().ok_or(UNAVAILABLE)?;
    let mut parts = parent.components();
    let Some(Component::Prefix(prefix)) = parts.next() else {
        return Err(UNAVAILABLE.into());
    };
    let std::path::Prefix::Disk(letter) = prefix.kind() else {
        return Err(UNAVAILABLE.into());
    };
    if parts.next() != Some(Component::RootDir) {
        return Err(UNAVAILABLE.into());
    }
    let mut path = PathBuf::from(format!("{}:\\", letter as char));
    let drive = wide(&path);
    // SAFETY: drive 为以 NUL 结尾的本地驱动器根目录。
    if unsafe { GetDriveTypeW(drive.as_ptr()) } != DRIVE_FIXED {
        return Err(UNAVAILABLE.into());
    }
    let mut guards = vec![];
    for part in parts {
        let Component::Normal(item) = part else {
            return Err(UNAVAILABLE.into());
        };
        path.push(item);
        if path == parent && !path.try_exists().map_err(|_| UNAVAILABLE)? {
            if item != ".ssh" {
                return Err(UNAVAILABLE.into());
            }
            fs::create_dir(&path).map_err(|_| UNAVAILABLE)?;
        }
        // 不共享删除权限，防止检查到追加期间路径被替换成链接。
        let dir = OpenOptions::new()
            .access_mode(FILE_READ_ATTRIBUTES)
            .share_mode(FILE_SHARE_READ | FILE_SHARE_WRITE)
            .custom_flags(FILE_FLAG_OPEN_REPARSE_POINT | FILE_FLAG_BACKUP_SEMANTICS)
            .open(&path)
            .map_err(|_| UNAVAILABLE)?;
        checked(&dir, true)?;
        guards.push(dir);
    }
    if guards.is_empty() {
        return Err(UNAVAILABLE.into());
    }
    Ok(guards)
}
fn open_trust(path: &Path, new: bool) -> io::Result<File> {
    OpenOptions::new()
        .read(true)
        .write(true)
        .create_new(new)
        .share_mode(FILE_SHARE_READ)
        .custom_flags(FILE_FLAG_OPEN_REPARSE_POINT)
        .open(path)
}
fn check_layout(bytes: &[u8]) -> Result<(), String> {
    const BAD: &str = "现有主机记录的编码或格式不受支持，已保留原文件。";
    if bytes.len() as u64 > MAX
        || bytes.contains(&0)
        || bytes.starts_with(b"\xef\xbb\xbf")
        || std::str::from_utf8(bytes).is_err()
    {
        return Err(BAD.into());
    }
    // OpenSSH 的查找工具可能忽略不认识的标记。不能把解析失败视为首次使用。
    for raw in bytes.split(|b| *b == b'\n') {
        let line = raw.strip_suffix(b"\r").unwrap_or(raw);
        if line.iter().any(|b| b.is_ascii_control() && *b != b'\t') {
            return Err(BAD.into());
        }
        let line = line.trim_ascii();
        if line.is_empty() || line.starts_with(b"#") {
            continue;
        }
        let mut parts = line
            .split(|b| b.is_ascii_whitespace())
            .filter(|s| !s.is_empty());
        let hosts = match parts.next().ok_or(BAD)? {
            b"@revoked" | b"@cert-authority" => parts.next().ok_or(BAD)?,
            first => first,
        };
        if line.len() > 16384
            || hosts.starts_with(b"@")
            || hosts.starts_with(b"#")
            || parts.next().is_none()
            || parts.next().is_none()
        {
            return Err(BAD.into());
        }
    }
    Ok(())
}

fn save(
    endpoint: &SocketAddrV4,
    approved: &HostKey,
    files: &[PathBuf],
    cancelled: &dyn Fn() -> bool,
) -> Result<Existing, String> {
    let primary = files.first().ok_or(IO_ERROR)?;
    if cancelled() {
        return Err(CANCELED.into());
    }
    approved.verify_format(cancelled)?;
    if inspect(endpoint, files, cancelled)?.is_some() {
        return Err(CHANGED.into());
    }
    if cancelled() {
        return Err(CANCELED.into());
    }
    let _dirs = protect_folders(primary)?;
    // Windows OpenSSH 查询时不能同时持有写句柄。先锁定只读快照，排除已有条目，
    // 再用独占写句柄逐字节核对原文。原本不存在时只允许原子新建。
    let before = match OpenOptions::new()
        .read(true)
        .share_mode(FILE_SHARE_READ)
        .custom_flags(FILE_FLAG_OPEN_REPARSE_POINT)
        .open(primary)
    {
        Ok(file) => {
            checked(&file, false)?;
            Some(file)
        }
        Err(e) if e.kind() == io::ErrorKind::NotFound => None,
        Err(_) => return Err(UNAVAILABLE.into()),
    };
    let mut original = Vec::new();
    if let Some(file) = &before {
        file.take(MAX + 1)
            .read_to_end(&mut original)
            .map_err(|_| UNAVAILABLE)?;
    }
    let size = original.len() as u64;
    check_layout(&original)?;
    // 同时保护其他现存的默认信任文件，异常记录可能出现在用户或全局的备用文件中。
    let mut other_files = Vec::new();
    for path in files.iter().skip(1) {
        if cancelled() {
            return Err(CANCELED.into());
        }
        if !super::available(path)? {
            continue;
        }
        let input = OpenOptions::new()
            .read(true)
            .share_mode(FILE_SHARE_READ)
            .custom_flags(FILE_FLAG_OPEN_REPARSE_POINT)
            .open(path)
            .map_err(|_| UNAVAILABLE)?;
        use std::os::windows::fs::MetadataExt;
        let meta = input.metadata().map_err(|_| UNAVAILABLE)?;
        if !meta.is_file() || meta.file_attributes() & FILE_ATTRIBUTE_REPARSE_POINT != 0 {
            return Err(UNAVAILABLE.into());
        }
        let mut bytes = Vec::new();
        (&input)
            .take(MAX + 1)
            .read_to_end(&mut bytes)
            .map_err(|_| UNAVAILABLE)?;
        check_layout(&bytes)?;
        other_files.push(input);
    }
    // 持有快照时再次查找，包含散列地址、通配符、机构和撤销记录。
    if inspect(endpoint, files, cancelled)?.is_some() {
        return Err(CHANGED.into());
    }
    let eol = if original.windows(2).any(|a| a == b"\r\n") {
        "\r\n"
    } else {
        "\n"
    };
    let separator = if original.is_empty() || original.ends_with(b"\n") {
        ""
    } else {
        eol
    };
    let record = format!("{separator}{} {}{eol}", target(endpoint), approved.line());
    if size + record.len() as u64 > MAX {
        return Err(UNAVAILABLE.into());
    }
    if cancelled() {
        return Err(CANCELED.into());
    }
    let new = before.is_none();
    drop(before);
    let mut file = open_trust(primary, new).map_err(|_| UNAVAILABLE)?;
    checked(&file, false)?;
    if file.metadata().map_err(|_| UNAVAILABLE)?.len() != size {
        return Err(CHANGED.into());
    }
    let mut buf = [0u8; 16384];
    for part in original.chunks(buf.len()) {
        let n = part.len();
        file.read_exact(&mut buf[..n]).map_err(|_| CHANGED)?;
        if &buf[..n] != part {
            return Err(CHANGED.into());
        }
    }
    if file.seek(SeekFrom::End(0)).map_err(|_| UNAVAILABLE)? != size {
        return Err(CHANGED.into());
    }
    checked(&file, false)?;
    if cancelled() {
        return Err(CANCELED.into());
    }
    if file
        .write_all(record.as_bytes())
        .and_then(|_| file.sync_all())
        .is_err()
    {
        // 句柄仍禁止其他写入。只回退本次追加的尾部。
        file.set_len(size)
            .and_then(|_| file.sync_all())
            .map_err(|_| VERIFY_FAILED)?;
        return Err(UNAVAILABLE.into());
    }
    let mut tail = vec![0; record.len()];
    if file
        .seek(SeekFrom::Start(size))
        .and_then(|_| file.read_exact(&mut tail))
        .is_err()
        || tail != record.as_bytes()
    {
        file.set_len(size)
            .and_then(|_| file.sync_all())
            .map_err(|_| VERIFY_FAILED)?;
        return Err("未能复核追加内容，已恢复原文件。".into());
    }
    drop(file);
    // 句柄关闭后有可能出现用户的其他修改。此后只读检查，不回滚第三方的写入。
    let verified = inspect(endpoint, files, &|| false).ok().flatten();
    if let Some(known) = verified
        && known.matches_one(approved)
    {
        return Ok(known);
    }
    Err(VERIFY_FAILED.into())
}
pub(crate) fn remember(
    endpoint: &SocketAddrV4,
    key: &HostKey,
    cancelled: &dyn Fn() -> bool,
) -> Result<Existing, String> {
    let files = paths()?;
    #[cfg(test)]
    {
        // 测试只允许在回环服务器临时目录下的 .ssh 中写入，首次使用时该子目录尚不存在。
        let expected = crate::system::fixture_hosts()?;
        let parent = expected.parent().ok_or(UNAVAILABLE)?;
        if files.as_slice() != [expected.clone()]
            || parent.file_name() != Some(std::ffi::OsStr::new(".ssh"))
        {
            return Err(UNAVAILABLE.into());
        }
    }
    save(endpoint, key, &files, cancelled)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::system::host_key::DEMO;
    use std::net::Ipv4Addr;
    fn example(port: &str) -> SocketAddrV4 {
        SocketAddrV4::new(Ipv4Addr::new(192, 0, 2, 7), port.parse().unwrap())
    }
    fn tmp() -> PathBuf {
        let dir = std::env::temp_dir().join(format!(
            "首次主机信任 {}",
            crate::common::random_u64().unwrap()
        ));
        fs::create_dir(&dir).unwrap();
        dir
    }
    #[test]
    fn register_absent_only_preserves_other_hosts_and_uses_exact_port() {
        let dir = tmp();
        let folder = dir.join(".ssh");
        let file = folder.join("known_hosts");
        let files = [file.clone()];
        let key = HostKey::parse(DEMO).unwrap();
        let commit = |p| save(&example(p), &key, &files, &|| false);
        assert!(save(&example("22"), &key, &files, &|| true).is_err());
        assert!(!folder.exists());
        let trusted = commit("22").unwrap();
        assert_eq!(trusted.keys, [key.label()]);
        let once = format!("192.0.2.7 {DEMO}\n");
        assert_eq!(fs::read_to_string(&file).unwrap(), once);
        assert_eq!(commit("22").unwrap_err(), CHANGED);
        let original = format!("# 原有内容\r\n{once}# no final newline");
        fs::write(&file, &original).unwrap();
        commit("2222").unwrap();
        assert_eq!(
            fs::read_to_string(&file).unwrap(),
            format!("{original}\r\n[192.0.2.7]:2222 {DEMO}\r\n")
        );
        assert_eq!(commit("2222").unwrap_err(), CHANGED);
        assert_eq!(fs::read_dir(&folder).unwrap().count(), 1);
        fs::remove_file(file).unwrap();
        fs::remove_dir(folder).unwrap();
        fs::remove_dir(dir).unwrap();
    }
    #[test]
    fn no_overwrite_on_conflict_revoke_busy_hardlink_or_bad_input() {
        let dir = tmp();
        let file = dir.join("known_hosts");
        let common = dir.join("ssh_known_hosts");
        let files = [file.clone(), common.clone()];
        let key = HostKey::parse(DEMO).unwrap();
        let commit = || save(&example("22"), &key, &files, &|| false);
        let row = format!("192.0.2.7 {DEMO}\n");
        for sample in [
            row.clone(),
            format!("@revoked {row}"),
            format!("@cert-authority {row}"),
            "unreadable".into(),
            "192.0.2.7 ssh-ed25519 BAD\n".into(),
            format!("@unsupported {row}"),
            format!("192.0.2.* {DEMO}\n"),
            format!("192.0.2.10,192.0.2.7 {DEMO}\n"),
            "# bad\0".into(),
        ] {
            fs::write(&file, &sample).unwrap();
            assert!(commit().is_err(), "不应追加到 {sample:?}");
            assert_eq!(fs::read_to_string(&file).unwrap(), sample);
        }
        fs::write(&file, b"# protect\n").unwrap();
        fs::write(&common, &row).unwrap();
        assert!(commit().is_err());
        assert_eq!(fs::read_to_string(&common).unwrap(), row);
        fs::write(&common, format!("@unsupported {row}")).unwrap();
        assert!(commit().is_err());
        assert_eq!(fs::read(&file).unwrap(), b"# protect\n");
        fs::remove_file(&common).unwrap();
        let locked = open_trust(&file, false).unwrap();
        assert!(commit().is_err());
        drop(locked);
        fs::hard_link(&file, &common).unwrap();
        assert!(commit().is_err());
        assert_eq!(fs::read(&file).unwrap(), b"# protect\n");
        fs::remove_file(file).unwrap();
        fs::remove_file(common).unwrap();
        fs::remove_dir(dir).unwrap();
    }
}
