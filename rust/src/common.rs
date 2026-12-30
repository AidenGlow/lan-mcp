use serde_json::Value;
use std::{
    ffi::OsStr,
    io::{self, Read, Write},
    os::windows::ffi::OsStrExt,
};

pub const REQUEST_CAP: usize = 3 * 1024 * 1024;
pub const RESPONSE_CAP: usize = 2 * 1024 * 1024;

pub fn wide(s: impl AsRef<OsStr>) -> Vec<u16> {
    s.as_ref().encode_wide().chain([0]).collect()
}

pub fn publish(temp: &std::path::Path, target: &std::path::Path, replace: bool) -> io::Result<()> {
    use std::ptr::null;
    use windows_sys::Win32::Storage::FileSystem::{
        MOVEFILE_WRITE_THROUGH, MoveFileExW, ReplaceFileW,
    };
    let from = wide(temp);
    let to = wide(target);
    // SAFETY: 两个以 NUL 结尾的路径在调用期间保持有效。新文件绝不覆盖同名目标。
    let ok = unsafe {
        if replace {
            ReplaceFileW(to.as_ptr(), from.as_ptr(), null(), 0, null(), null())
        } else {
            MoveFileExW(from.as_ptr(), to.as_ptr(), MOVEFILE_WRITE_THROUGH)
        }
    };
    if ok == 0 {
        Err(io::Error::last_os_error())
    } else {
        Ok(())
    }
}
pub fn random_u64() -> io::Result<u64> {
    let mut b = [0u8; 8];
    getrandom::fill(&mut b).map_err(|_| io::Error::other("Windows 随机数不可用"))?;
    Ok(u64::from_ne_bytes(b))
}
pub fn read_bytes(input: &mut impl Read, limit: usize) -> io::Result<Vec<u8>> {
    let mut size = [0; 4];
    input.read_exact(&mut size)?;
    let n = u32::from_be_bytes(size) as usize;
    if n == 0 || n > limit {
        return Err(io::Error::new(io::ErrorKind::InvalidData, "长度无效"));
    }
    let mut bytes = vec![0; n];
    input.read_exact(&mut bytes)?;
    Ok(bytes)
}
pub fn write_bytes(out: &mut impl Write, bytes: &[u8], limit: usize) -> io::Result<()> {
    if bytes.is_empty() || bytes.len() > limit {
        return Err(io::Error::new(io::ErrorKind::InvalidData, "消息过大"));
    }
    out.write_all(&(bytes.len() as u32).to_be_bytes())?;
    out.write_all(bytes)?;
    out.flush()
}
pub fn recv(input: &mut impl Read, limit: usize) -> io::Result<Value> {
    let item: Value = serde_json::from_slice(&read_bytes(input, limit)?)?;
    if !item.is_object() {
        return Err(io::Error::new(io::ErrorKind::InvalidData, "需要对象"));
    }
    Ok(item)
}
pub fn send(out: &mut impl Write, item: &Value, limit: usize) -> io::Result<()> {
    write_bytes(out, &serde_json::to_vec(item)?, limit)
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn frames() {
        let item = serde_json::json!({"text":"测试"});
        let mut bytes = vec![];
        send(&mut bytes, &item, 1024).unwrap();
        assert_eq!(recv(&mut &bytes[..], 1024).unwrap(), item);
        assert!(recv(&mut &bytes[..], 1).is_err());
        assert!(recv(&mut &bytes[..3], 1024).is_err());
        for payload in [
            vec![0, 0, 0, 0],
            vec![0xff; 4],
            vec![0, 0, 0, 2, b'[', b']'],
        ] {
            assert!(recv(&mut &payload[..], 256).is_err());
        }
    }
}
