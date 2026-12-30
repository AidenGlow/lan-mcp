//! 用户明确点击并确认后才向本机配置追加独立的 MCP 表。
use crate::common::random_u64;
use std::{
    env,
    fs::{self, OpenOptions},
    io::{self, Write},
    path::{Path, PathBuf},
};

pub const NAME: &str = "lan_desktop_rust";

pub fn target() -> Result<PathBuf, String> {
    let home = env::var_os("CODEX_HOME")
        .filter(|s| !s.is_empty())
        .map(PathBuf::from)
        .or_else(|| env::var_os("USERPROFILE").map(|s| PathBuf::from(s).join(".codex")))
        .ok_or("无法定位本机 Codex 目录。")?;
    let s = home.to_string_lossy();
    if !home.is_absolute() || s.starts_with("\\\\") || s.starts_with("//") {
        return Err("Codex 配置目录必须是本机的绝对路径。".into());
    }
    Ok(home.join("config.toml"))
}
fn read(path: &Path) -> io::Result<Option<Vec<u8>>> {
    match fs::symlink_metadata(path) {
        Ok(meta) if !meta.file_type().is_file() || meta.len() > 4 * 1024 * 1024 => {
            Err(io::Error::other("配置不是普通文件或超过 4 MiB"))
        }
        Ok(_) => fs::read(path).map(Some),
        Err(e) if e.kind() == io::ErrorKind::NotFound => Ok(None),
        Err(e) => Err(e),
    }
}
fn parsed(data: &[u8]) -> Result<toml::Table, String> {
    let text = std::str::from_utf8(data).map_err(|_| "配置文件需要 UTF-8 编码。")?;
    toml::from_str(text.trim_start_matches('\u{feff}'))
        .map_err(|_| "原有 TOML 配置无法解析，未更改。".into())
}
/// 只说明本地配置文件里的声明。应用是否已重启、MCP 是否在线需另行确认。
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Registration {
    Absent,
    Ready,
    Disabled,
    Conflict,
    Unreadable,
}
fn registration(old: &toml::Value, exe: &str) -> Registration {
    if old.get("command").and_then(toml::Value::as_str) != Some(exe)
        || !old
            .get("args")
            .and_then(toml::Value::as_array)
            .is_some_and(|v| v.len() == 1 && v[0].as_str() == Some("--stdio"))
    {
        return Registration::Conflict;
    }
    match old.get("enabled") {
        None | Some(toml::Value::Boolean(true)) => Registration::Ready,
        Some(toml::Value::Boolean(false)) => Registration::Disabled,
        _ => Registration::Conflict,
    }
}
fn probe_file(path: &Path, exe: &Path) -> Registration {
    let Some(exe) = exe.to_str() else {
        return Registration::Unreadable;
    };
    let bytes = match read(path) {
        Ok(None) => return Registration::Absent,
        Ok(Some(v)) => v,
        Err(_) => return Registration::Unreadable,
    };
    let Ok(root) = parsed(&bytes) else {
        return Registration::Unreadable;
    };
    let Some(servers) = root.get("mcp_servers") else {
        return Registration::Absent;
    };
    let Some(table) = servers.as_table() else {
        return Registration::Unreadable;
    };
    table
        .get(NAME)
        .map_or(Registration::Absent, |old| registration(old, exe))
}
pub fn probe() -> Registration {
    match (target(), env::current_exe()) {
        (Ok(path), Ok(exe)) => probe_file(&path, &exe),
        _ => Registration::Unreadable,
    }
}
fn prepare(data: &[u8], exe: &str) -> Result<Option<Vec<u8>>, String> {
    let mut before = parsed(data)?;
    let nl = if data.windows(2).any(|s| s == b"\r\n") {
        "\r\n"
    } else {
        "\n"
    };
    let table = before
        .entry("mcp_servers")
        .or_insert_with(|| toml::Value::Table(toml::Table::new()));
    let servers = table.as_table_mut().ok_or("mcp_servers 类型无效。")?;
    if let Some(old) = servers.get(NAME) {
        if registration(old, exe) == Registration::Ready {
            return Ok(None);
        }
        return Err("已有同名的 lan_desktop_rust 配置。请先检查，未覆盖。".into());
    }
    let section = format!(
        "{nl}[mcp_servers.{NAME}]{nl}command = {}{nl}args = [\"--stdio\"]{nl}startup_timeout_sec = 15{nl}",
        serde_json::Value::String(exe.into())
    );
    let extra = parsed(section.as_bytes())?;
    servers.insert(NAME.into(), extra["mcp_servers"][NAME].clone());
    let mut next = data.to_vec();
    next.extend_from_slice(section.as_bytes());
    if parsed(&next)? != before {
        return Err("验证未通过，未写入配置。".into());
    }
    Ok(Some(next))
}

pub fn register(path: &Path, exe: &Path) -> Result<&'static str, String> {
    let exe = exe.to_str().ok_or("程序路径包含无效的字符。")?;
    let original = read(path).map_err(|_| "无法读取原有配置。")?;
    let Some(next) = prepare(original.as_deref().unwrap_or_default(), exe)? else {
        return Ok("已接入，无需重复配置。若刚刚升级，请重启 Codex。");
    };
    let parent = path.parent().ok_or("配置位置无效。")?;
    fs::create_dir_all(parent).map_err(|_| "无法创建配置目录。")?;
    let tmp = parent.join(format!(
        ".lan-{:016x}.tmp",
        random_u64().map_err(|_| "无法创建临时文件。")?
    ));
    let mut file = OpenOptions::new()
        .write(true)
        .create_new(true)
        .open(&tmp)
        .map_err(|_| "无法创建临时配置。")?;
    let write_result = file.write_all(&next).and_then(|_| file.sync_all());
    drop(file);
    let result = (|| -> Result<(), String> {
        write_result.map_err(|_| "写入临时文件失败。")?;
        if read(path).map_err(|_| "无法复核配置。")? != original {
            return Err("配置正在被其他程序修改，请重试。".into());
        }
        crate::common::publish(&tmp, path, original.is_some())
            .map_err(|e| format!("无法提交配置，请检查权限或文件冲突。{e}"))?;
        Ok(())
    })();
    let _ = fs::remove_file(&tmp);
    result?;
    Ok("已接入 lan_desktop_rust。请保留程序路径，完全退出并重启 Codex。")
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn preserve_and_idempotent() {
        let old = "\u{feff}# 保留\r\n[mcp_servers.lan_desktop]\r\ncommand = 'legacy.exe'\r\n";
        let new = prepare(old.as_bytes(), r"F:\目录\程序.exe")
            .unwrap()
            .unwrap();
        assert!(new.starts_with(old.as_bytes()));
        assert!(prepare(&new, r"F:\目录\程序.exe").unwrap().is_none());
        assert!(prepare(&new, "other").is_err());
        assert!(prepare(b"foo = [", "new").is_err());
        assert!(prepare(b"mcp_servers = 1", "new").is_err());
    }
    #[test]
    fn read_only_check_never_registers_or_overwrites() {
        use Registration::*;
        let dir = env::temp_dir().join(format!("probe-{}", random_u64().unwrap()));
        let file = dir.join("config.toml");
        let exe = Path::new(r"D:\便携程序\远控MCP.exe");
        assert_eq!(probe_file(&file, exe), Absent);
        assert!(!dir.exists());
        fs::create_dir(&dir).unwrap();
        let config = String::from_utf8(
            prepare(b"# keep\r\n", exe.to_str().unwrap())
                .unwrap()
                .unwrap(),
        )
        .unwrap();
        for (data, state) in [
            (config.clone(), Ready),
            (format!("{config}enabled = false\n"), Disabled),
            (config.replace("--stdio", "wrong"), Conflict),
            (config.replace("远控MCP", "旧版"), Conflict),
            ("# fresh".into(), Absent),
            ("mcp_servers = 1".into(), Unreadable),
            ("[bad".into(), Unreadable),
        ] {
            fs::write(&file, &data).unwrap();
            assert_eq!(probe_file(&file, exe), state);
            if matches!(state, Disabled | Conflict | Unreadable) {
                assert!(register(&file, exe).is_err());
            }
            assert_eq!(fs::read_to_string(&file).unwrap(), data);
        }
        fs::remove_file(file).unwrap();
        fs::remove_dir(dir).unwrap();
    }
    #[test]
    fn real_config_in_temp() {
        let dir = env::temp_dir().join(format!("check-{}", random_u64().unwrap()));
        let file = dir.join("config.toml");
        let exe = env::current_exe().unwrap();
        register(&file, &exe).unwrap();
        let old = fs::read(&file).unwrap();
        register(&file, &exe).unwrap();
        assert_eq!(old, fs::read(&file).unwrap());
        fs::write(&file, b"# preserve\r\n").unwrap();
        register(&file, &exe).unwrap();
        assert!(fs::read(&file).unwrap().starts_with(b"# preserve\r\n"));
        fs::remove_file(file).unwrap();
        fs::remove_dir(dir).unwrap();
    }
}
