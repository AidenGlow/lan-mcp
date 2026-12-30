//! 仅在本机用户点保存时创建便携资料。DPAPI 使用当前 Windows 用户范围，文件名绑定用途。
use crate::common::{publish, random_u64};
use serde::{Serialize, de::DeserializeOwned};
use std::{
    fs::{self, OpenOptions},
    io::{Read, Write},
    os::windows::fs::{MetadataExt, OpenOptionsExt},
    path::PathBuf,
    ptr::{null, null_mut},
};
use windows_sys::Win32::{
    Foundation::LocalFree,
    Security::Cryptography::*,
    Storage::FileSystem::{
        FILE_ATTRIBUTE_REPARSE_POINT, FILE_FLAG_OPEN_REPARSE_POINT, FILE_SHARE_READ,
    },
};
const CAP: usize = 24 * 1024 * 1024;
const ACCESS: &str = "无法读写本机资料。请将 EXE 放在独立、可写的本地文件夹内。";
const INVALID: &str = "本机资料已损坏或属于其他 Windows 用户，未覆盖原文件。";
fn protect(name: &str, raw: &[u8], seal: bool) -> Result<Vec<u8>, String> {
    if raw.is_empty() || raw.len() > CAP {
        return Err(INVALID.into());
    }
    let blob = |b: &[u8]| CRYPT_INTEGER_BLOB {
        cbData: b.len() as u32,
        pbData: b.as_ptr().cast_mut(),
    };
    let (input, entropy) = (blob(raw), blob(name.as_bytes()));
    let mut result = CRYPT_INTEGER_BLOB::default();
    // SAFETY: 输入只读，系统分配输出。复制完成后由 LocalFree 释放。
    unsafe {
        let ok = if seal {
            CryptProtectData(
                &input,
                null(),
                &entropy,
                null(),
                null(),
                CRYPTPROTECT_UI_FORBIDDEN,
                &mut result,
            )
        } else {
            CryptUnprotectData(
                &input,
                null_mut(),
                &entropy,
                null(),
                null(),
                CRYPTPROTECT_UI_FORBIDDEN,
                &mut result,
            )
        };
        if ok == 0 || result.pbData.is_null() {
            return Err(INVALID.into());
        }
        let n = result.cbData as usize;
        let data = (n <= CAP).then(|| std::slice::from_raw_parts(result.pbData, n).to_vec());
        LocalFree(result.pbData.cast());
        data.ok_or_else(|| INVALID.into())
    }
}
fn file(name: &str) -> Result<PathBuf, String> {
    let exe = std::env::current_exe().map_err(|_| ACCESS)?;
    let dir = exe.parent().ok_or(ACCESS)?;
    if !name.starts_with("远控MCP.")
        || name.contains(['/', '\\', ':'])
        || dir.to_string_lossy().starts_with("\\\\")
    {
        return Err(ACCESS.into());
    }
    Ok(dir.join(name))
}
pub fn load<T: DeserializeOwned>(name: &str) -> Result<Option<T>, String> {
    let path = file(name)?;
    let input = match OpenOptions::new()
        .read(true)
        .custom_flags(FILE_FLAG_OPEN_REPARSE_POINT)
        .share_mode(FILE_SHARE_READ)
        .open(path)
    {
        Ok(f) => f,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(None),
        _ => return Err(ACCESS.into()),
    };
    let meta = input.metadata().map_err(|_| ACCESS)?;
    if !meta.is_file()
        || meta.file_attributes() & FILE_ATTRIBUTE_REPARSE_POINT != 0
        || meta.len() > CAP as u64
    {
        return Err(INVALID.into());
    }
    let mut data = Vec::new();
    input
        .take((CAP + 1) as u64)
        .read_to_end(&mut data)
        .map_err(|_| ACCESS)?;
    serde_json::from_slice(&protect(name, &data, false)?)
        .map(Some)
        .map_err(|_| INVALID.into())
}
pub fn save<T: Serialize>(name: &str, item: &T) -> Result<(), String> {
    let path = file(name)?;
    let replace = load::<serde_json::Value>(name)?.is_some();
    let plain = serde_json::to_vec(item).map_err(|_| ACCESS)?;
    let bytes = protect(name, &plain, true)?;
    let tmp = path.with_file_name(format!(
        ".mcp-local-{:016x}.tmp",
        random_u64().map_err(|_| ACCESS)?
    ));
    let mut f = OpenOptions::new()
        .create_new(true)
        .write(true)
        .share_mode(0)
        .open(&tmp)
        .map_err(|_| ACCESS)?;
    let outcome = f.write_all(&bytes).and_then(|_| f.sync_all());
    drop(f);
    if outcome.and_then(|_| publish(&tmp, &path, replace)).is_err() {
        let _ = fs::remove_file(tmp);
        return Err(ACCESS.into());
    }
    Ok(())
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn protected_data_is_bound_to_its_local_use() {
        let msg = "项目内测试内容".as_bytes();
        let blob = protect("versions", msg, true).unwrap();
        assert_ne!(blob.as_slice(), msg);
        assert_eq!(protect("versions", &blob, false).unwrap(), msg);
        assert!(protect("devices", &blob, false).is_err());
        assert!(file("../outside").is_err());
    }
    #[test]
    fn sidecar_roundtrip_and_corruption_guard() {
        let n = format!("远控MCP.test-{}.dat", random_u64().unwrap());
        let path = file(&n).unwrap();
        assert!(load::<String>(&n).unwrap().is_none());
        save(&n, &"一版").unwrap();
        save(&n, &"二版").unwrap();
        assert_eq!(load::<String>(&n).unwrap().unwrap(), "二版");
        fs::write(&path, "invalid").unwrap();
        assert!(save(&n, &"三版").is_err());
        assert_eq!(fs::read_to_string(&path).unwrap(), "invalid");
        fs::remove_file(path).unwrap();
    }
}
