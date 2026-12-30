//! 可在已配对的两个本机窗口间核对的 SSH 服务器公开密钥。
//! 不接收主机名、地址、路径、选项、用户身份或注释。只允许一条规范公钥。
use super::{client_dir, drain, public_fingerprint};
use base64::{Engine, engine::general_purpose::STANDARD};
use std::{
    io::Write,
    os::windows::process::CommandExt,
    process::{Command, Stdio},
    thread,
    time::{Duration, Instant},
};
use windows_sys::Win32::System::Threading::CREATE_NO_WINDOW;

const INVALID: &str = "收到的主机公钥无效，无法登记。请在被控端核对服务和公开指纹。";
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct HostKey {
    line: String,
    label: String,
    digest: String,
}
impl HostKey {
    pub(super) fn from_file(raw: &str, expected: &str) -> Option<Self> {
        // Windows 的 .pub 文件通常以 CRLF 结束，拒绝同一文件中混入其他密钥或控制字符。
        let row = raw.lines().next()?;
        if raw.lines().count() != 1 || row.bytes().any(|b| b.is_ascii_control() && b != b'\t') {
            return None;
        }
        let mut parts = row.split_ascii_whitespace();
        let kind = parts.next()?;
        if kind != expected {
            return None;
        }
        let key = parts.next()?;
        Self::parse(&format!("{kind} {key}")).ok()
    }
    pub fn parse(line: &str) -> Result<Self, String> {
        if !line.is_ascii() || line.len() > 1700 {
            return Err(INVALID.into());
        }
        let (kind, blob) = line.split_once(' ').ok_or(INVALID)?;
        let name = match kind {
            "ssh-ed25519" => "ED25519",
            "ecdsa-sha2-nistp256" => "ECDSA",
            "ssh-rsa" => "RSA",
            _ => return Err(INVALID.into()),
        };
        let bytes = STANDARD.decode(blob).map_err(|_| INVALID)?;
        if STANDARD.encode(&bytes) != blob {
            return Err(INVALID.into());
        }
        let digest = public_fingerprint(line, kind).ok_or(INVALID)?;
        Ok(Self {
            line: line.to_owned(),
            label: format!("{name}\n{digest}"),
            digest,
        })
    }
    pub fn line(&self) -> &str {
        &self.line
    }
    pub fn label(&self) -> &str {
        &self.label
    }

    /// 交给本机 OpenSSH 对公开格式及位数做独立检查。输入来自标准输入，没有文件参数。
    pub fn verify_format(&self, cancelled: &dyn Fn() -> bool) -> Result<(), String> {
        let dir = client_dir()?;
        if cancelled() {
            return Err("已取消主机检查。".into());
        }
        let mut child = Command::new(dir.join("ssh-keygen.exe"))
            .current_dir(&dir)
            .creation_flags(CREATE_NO_WINDOW)
            .args(["-l", "-E", "sha256", "-f", "-"])
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::null())
            .spawn()
            .map_err(|_| "无法启动 Windows OpenSSH 公钥检查。")?;
        let output = drain(child.stdout.take().ok_or(INVALID)?);
        let wrote = child
            .stdin
            .take()
            .is_some_and(|mut pipe| writeln!(pipe, "{}", self.line).is_ok());
        let until = Instant::now() + Duration::from_secs(4);
        let ok = loop {
            match child.try_wait() {
                Ok(Some(status)) => break status.success(),
                Ok(None) if wrote && !cancelled() && Instant::now() < until => {
                    thread::sleep(Duration::from_millis(20))
                }
                _ => {
                    let _ = child.kill();
                    let _ = child.wait();
                    return Err("主机公钥检查已取消或超时。".into());
                }
            }
        };
        let data = output.join().map_err(|_| INVALID)?;
        let text = std::str::from_utf8(&data).map_err(|_| INVALID)?;
        let mut fields = text.split_ascii_whitespace();
        let bits = fields
            .next()
            .and_then(|s| s.parse::<u32>().ok())
            .ok_or(INVALID)?;
        let min = if self.line.starts_with("ssh-rsa ") {
            2048
        } else {
            256
        };
        if !wrote
            || !ok
            || cancelled()
            || text.lines().count() != 1
            || bits < min
            || fields.next() != Some(self.digest.as_str())
        {
            return Err(INVALID.into());
        }
        Ok(())
    }
}
#[cfg(test)]
pub const DEMO: &str =
    "ssh-ed25519 AAAAC3NzaC1lZDI1NTE5AAAAIAcHBwcHBwcHBwcHBwcHBwcHBwcHBwcHBwcHBwcHBwcH";
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn only_canonical_public_material_is_accepted() {
        let key = HostKey::from_file(&format!("{DEMO} computer@user\n"), "ssh-ed25519").unwrap();
        assert_eq!(key.line(), DEMO);
        assert!(key.label().starts_with("ED25519\nSHA256:"));
        assert!(!key.label().contains("user"));
        assert_eq!(
            HostKey::from_file(&format!("{DEMO}\r\n"), "ssh-ed25519"),
            Some(key.clone())
        );
        assert!(HostKey::from_file(&format!("{DEMO}\r\n{DEMO}"), "ssh-ed25519").is_none());
        assert!(HostKey::from_file(&format!("{DEMO} comment\0"), "ssh-ed25519").is_none());
        key.verify_format(&|| false).unwrap();
        assert!(key.verify_format(&|| true).is_err());
        for bad in [
            format!(" {DEMO}"),
            format!("{DEMO} comment"),
            format!("{DEMO}\n{DEMO}"),
            format!("* {DEMO}"),
            format!("@cert-authority {DEMO}"),
            format!("{DEMO}\0"),
            DEMO.replace("ssh-ed25519", "ssh-rsa"),
            "invalid".to_string(),
            "A".repeat(1701),
        ] {
            assert!(HostKey::parse(&bad).is_err());
        }
        let mut malformed = STANDARD.decode(DEMO.split_once(' ').unwrap().1).unwrap();
        malformed.pop();
        let line = format!("ssh-ed25519 {}", STANDARD.encode(malformed));
        assert!(
            HostKey::parse(&line)
                .and_then(|k| k.verify_format(&|| false))
                .is_err()
        );
    }
}
