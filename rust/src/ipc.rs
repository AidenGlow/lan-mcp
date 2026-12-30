//! 只接受同一个 Windows 登录会话内、同一路径同一用户的程序。禁止远程命名管道客户端。
use crate::{
    common::{REQUEST_CAP, RESPONSE_CAP, recv, send, wide},
    session::Broker,
    tools::Call,
};
use serde_json::{Value, json};
use std::{
    fs::{File, OpenOptions},
    io,
    os::windows::{
        fs::OpenOptionsExt,
        io::{AsRawHandle, FromRawHandle, OwnedHandle},
    },
    ptr::null_mut,
    thread,
    time::Duration,
};
use windows_sys::Win32::{
    Foundation::*,
    Security::{Authorization::*, *},
    Storage::FileSystem::{
        FILE_FLAG_FIRST_PIPE_INSTANCE, FlushFileBuffers, PIPE_ACCESS_DUPLEX,
        SECURITY_IDENTIFICATION,
    },
    System::{Pipes::*, Threading::*},
};

const OFFLINE: &str = "主控端未连接。请在 Rust 版窗口中完成配对并保持窗口运行。";
#[derive(PartialEq, Eq, Debug)]
struct Identity {
    user: String,
    session: u32,
    path: Vec<u16>,
}

fn identity(process: HANDLE) -> io::Result<Identity> {
    let mut raw = null_mut();
    // SAFETY: 调用者在本次查询期间持有进程句柄；新令牌及字符串在下面各释放一次。
    unsafe {
        if OpenProcessToken(process, TOKEN_QUERY, &mut raw) == 0 {
            return Err(io::Error::last_os_error());
        }
        let token = OwnedHandle::from_raw_handle(raw);
        let mut sid_buf = [0usize; 128];
        let mut n = 0;
        let mut session = 0u32;
        if GetTokenInformation(
            token.as_raw_handle(),
            TokenSessionId,
            (&mut session as *mut u32).cast(),
            4,
            &mut n,
        ) == 0
            || GetTokenInformation(
                token.as_raw_handle(),
                TokenUser,
                sid_buf.as_mut_ptr().cast(),
                size_of_val(&sid_buf) as u32,
                &mut n,
            ) == 0
        {
            return Err(io::Error::last_os_error());
        }
        let sid = (*(sid_buf.as_ptr().cast::<TOKEN_USER>())).User.Sid;
        let mut text = null_mut();
        if ConvertSidToStringSidW(sid, &mut text) == 0 {
            return Err(io::Error::last_os_error());
        }
        let mut len = 0;
        while *text.add(len) != 0 {
            len += 1
        }
        let user = String::from_utf16_lossy(std::slice::from_raw_parts(text, len));
        LocalFree(text.cast());
        let mut path = vec![0u16; 32768];
        let mut length = path.len() as u32;
        if QueryFullProcessImageNameW(process, 0, path.as_mut_ptr(), &mut length) == 0 {
            return Err(io::Error::last_os_error());
        }
        path.truncate(length as usize);
        Ok(Identity {
            user,
            session,
            path,
        })
    }
}
fn me() -> io::Result<Identity> {
    // SAFETY: 返回当前进程伪句柄，不需要关闭。
    identity(unsafe { GetCurrentProcess() })
}
// 单元测试在同一个进程内自建服务和客户端，避免与同时运行的双进程联调共用管道。
#[cfg(test)]
static UNIT_PIPE_SUFFIX: std::sync::OnceLock<String> = std::sync::OnceLock::new();

fn name(id: &Identity) -> String {
    #[cfg(test)]
    let suffix = UNIT_PIPE_SUFFIX.get().map_or("-local-test", String::as_str);
    #[cfg(not(test))]
    let suffix = "";
    format!(r"\\.\pipe\LanMcp-v2-{}-{}{suffix}", id.user, id.session)
}
fn same_image(file: &File, server: bool, local: &Identity) -> bool {
    let mut pid = 0;
    // SAFETY: file 是当前连接中的管道。只查询进程，不修改进程状态。
    unsafe {
        let ok = if server {
            GetNamedPipeServerProcessId(file.as_raw_handle(), &mut pid)
        } else {
            GetNamedPipeClientProcessId(file.as_raw_handle(), &mut pid)
        };
        if ok == 0 || pid == 0 {
            return false;
        }
        let raw = OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, 0, pid);
        if raw.is_null() {
            return false;
        }
        let process = OwnedHandle::from_raw_handle(raw);
        identity(process.as_raw_handle())
            .as_ref()
            .is_ok_and(|other| other == local)
    }
}
fn create(id: &Identity) -> io::Result<File> {
    let acl = wide(format!("D:P(A;;GA;;;{})", id.user));
    let path = wide(name(id));
    let mut sd = null_mut();
    // SAFETY: 安全描述符仅在 CreateNamedPipeW 调用时借给系统，句柄交给 File 所有。
    unsafe {
        if ConvertStringSecurityDescriptorToSecurityDescriptorW(
            acl.as_ptr(),
            SDDL_REVISION_1,
            &mut sd,
            null_mut(),
        ) == 0
        {
            return Err(io::Error::last_os_error());
        }
        let sa = SECURITY_ATTRIBUTES {
            nLength: size_of::<SECURITY_ATTRIBUTES>() as u32,
            lpSecurityDescriptor: sd,
            bInheritHandle: 0,
        };
        let raw = CreateNamedPipeW(
            path.as_ptr(),
            PIPE_ACCESS_DUPLEX | FILE_FLAG_FIRST_PIPE_INSTANCE,
            PIPE_TYPE_BYTE | PIPE_WAIT | PIPE_REJECT_REMOTE_CLIENTS,
            1,
            65536,
            65536,
            500,
            &sa,
        );
        let result = if raw == INVALID_HANDLE_VALUE {
            Err(io::Error::last_os_error())
        } else {
            Ok(File::from_raw_handle(raw))
        };
        LocalFree(sd);
        result
    }
}
fn serve_one(file: &mut File, broker: &Broker) -> io::Result<()> {
    let req = recv(file, REQUEST_CAP)?;
    let response = Call::parse(req).and_then(|req| {
        let peer = broker.lock().unwrap().clone().ok_or(OFFLINE)?;
        peer.call(req)
    });
    let payload = match response {
        Ok(v) => json!({"data":v}),
        Err(e) => json!({"error":e}),
    };
    send(file, &payload, RESPONSE_CAP)?;
    // SAFETY: 在断开该实例前必须等本机 stdio 对端读完缓冲区。
    unsafe {
        FlushFileBuffers(file.as_raw_handle());
    }
    Ok(())
}
pub fn start(broker: Broker) -> io::Result<()> {
    let id = me()?;
    let mut file = create(&id)?;
    thread::spawn(move || {
        loop {
            let h = file.as_raw_handle();
            // SAFETY: 单个线程独占同步管道，上一客户端已断开才会接收下一位。
            let ok = unsafe {
                ConnectNamedPipe(h, null_mut()) != 0 || GetLastError() == ERROR_PIPE_CONNECTED
            };
            if ok && same_image(&file, false, &id) {
                if let Err(_err) = serve_one(&mut file, &broker) {
                    #[cfg(test)]
                    eprintln!("test pipe transfer: {_err}");
                }
            } else {
                #[cfg(test)]
                eprintln!(
                    "test pipe rejected: connected={ok} err={}",
                    io::Error::last_os_error()
                );
            }
            // SAFETY: File 持有的管道句柄仍然有效。
            unsafe {
                DisconnectNamedPipe(h);
            }
            if !ok {
                thread::sleep(Duration::from_millis(50))
            }
        }
    });
    Ok(())
}
fn connect(id: &Identity) -> io::Result<File> {
    let path = name(id);
    for _ in 0..10 {
        match OpenOptions::new()
            .read(true)
            .write(true)
            .share_mode(0)
            .security_qos_flags(SECURITY_IDENTIFICATION)
            .open(&path)
        {
            Err(e) if e.raw_os_error() == Some(ERROR_PIPE_BUSY as i32) => {
                thread::sleep(Duration::from_millis(35))
            }
            other => return other,
        }
    }
    Err(io::Error::from_raw_os_error(ERROR_PIPE_BUSY as i32))
}
pub fn call(req: Call) -> Result<Value, String> {
    let local = me().map_err(|_| "无法读取 Windows 登录会话。")?;
    let mut file = connect(&local).map_err(|e| match e.raw_os_error().map(|n| n as u32) {
        Some(ERROR_ACCESS_DENIED) => {
            "Windows 拒绝访问本机通道，请检查是否为同一用户会话及当前应用策略。"
        }
        Some(ERROR_PIPE_BUSY) => "本机连接正在处理其他请求，请稍后重试。",
        _ => OFFLINE,
    })?;
    if !same_image(&file, true, &local) {
        return Err("主控窗口和 Codex 必须使用同一路径的 EXE。".into());
    }
    let item = serde_json::to_value(req).map_err(|_| "请求参数无效。")?;
    send(&mut file, &item, REQUEST_CAP).map_err(|_| "消息过大，或窗口已关闭。")?;
    let msg = recv(&mut file, RESPONSE_CAP).map_err(|_| OFFLINE)?;
    msg.get("data")
        .cloned()
        .ok_or_else(|| msg["error"].as_str().unwrap_or(OFFLINE).to_string())
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn restricted_pipe() {
        UNIT_PIPE_SUFFIX.get_or_init(|| format!("-local-test-unit-{}", std::process::id()));
        let who = me().unwrap();
        assert!(who.user.starts_with("S-1-"));
        let server = create(&who).unwrap();
        assert!(create(&who).is_err());
        drop(server);
        let broker = Broker::default();
        start(broker.clone()).unwrap();
        for _ in 0..3 {
            assert_eq!(call(Call::CommandList {}).unwrap_err(), OFFLINE);
        }
        let (host, _guest, peer) = crate::session::tests::approved(crate::tools::HostTools {
            window: None,
            ssh: false,
            hostname: true,
            docs: None,
        });
        *broker.lock().unwrap() = Some(peer);
        let run = |id| {
            crate::mcp::respond(
                json!({"jsonrpc":"2.0","id":id,"method":"tools/call",
                 "params":{"name":"CommandRun","arguments":{"name":"hostname"}}}),
                &call,
            )
            .unwrap()
        };
        let first = run(1);
        assert_eq!(first["result"]["isError"], false, "{first}");
        let output: Value =
            serde_json::from_str(first["result"]["content"][0]["text"].as_str().unwrap()).unwrap();
        assert_eq!(output["stdout"], crate::system::computer_name().unwrap());
        host.stop();
        assert_eq!(run(2)["result"]["isError"], true);
        broker.lock().unwrap().take();
    }
}
