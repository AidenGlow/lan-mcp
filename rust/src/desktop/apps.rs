//! 固定的 Windows 图形应用。仅接受枚举，不支持命令串、路径、文件、参数或应用注册表项。
use super::*;
use std::path::PathBuf;

#[derive(Clone, Copy, PartialEq, Eq, Debug, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Builtin {
    Calculator,
    Notepad,
}
impl Builtin {
    pub fn label(self) -> &'static str {
        match self {
            Self::Calculator => "打开计算器",
            Self::Notepad => "打开记事本",
        }
    }
    fn executable(self) -> Result<PathBuf, String> {
        let mut path = crate::system::system_dir()?;
        if !path.is_absolute() {
            return Err("Windows 系统目录无效。".into());
        }
        path.push(match self {
            Self::Calculator => "calc.exe",
            Self::Notepad => "notepad.exe",
        });
        Ok(path)
    }
    pub fn available(self) -> bool {
        self.executable().is_ok_and(|file| file.is_file())
    }
    pub(crate) fn open(self, cancelled: &dyn Fn() -> bool) -> Result<Value, String> {
        let path = self.executable()?;
        if !path.is_file() {
            return Err("这台电脑没有对应的 Windows 应用入口。".into());
        }
        if process_info(std::process::id()).is_none() {
            return Err("请使用普通用户权限运行本工具。".into());
        }
        if cancelled() {
            return Err(CANCEL.into());
        }
        #[cfg(test)]
        let simulated = true;
        #[cfg(not(test))]
        let simulated = {
            use std::process::{Command, Stdio};
            let mut app = Command::new(&path);
            app.current_dir(path.parent().ok_or("系统目录无效。")?)
                .stdin(Stdio::null())
                .stdout(Stdio::null())
                .stderr(Stdio::null());
            if cancelled() {
                return Err(CANCEL.into());
            }
            let child = app.spawn().map_err(|_| "Windows 未接受应用启动请求。")?;
            // Windows 可能将请求交给已运行的应用。启动不将新窗口加入共享列表。
            drop(child);
            false
        };
        Ok(json!({"app":self,"launch_requested":true,"added_to_share":false,"simulated":simulated}))
    }
}

// 拖动窗口的常见用法。只允许在原显示器的工作区内左右排布。
fn half(work: RECT, right: bool) -> Option<(i32, i32, i32, i32)> {
    let w = work.right.checked_sub(work.left)?;
    let h = work.bottom.checked_sub(work.top)?;
    if w < 2 || h < 1 {
        return None;
    }
    let split = work.left.checked_add(w / 2)?;
    Some(if right {
        (split, work.top, work.right.checked_sub(split)?, h)
    } else {
        (work.left, work.top, w / 2, h)
    })
}
impl Target {
    pub(super) fn arrange(&self, right: bool, stop: &dyn Fn() -> bool) -> Result<Value, String> {
        let hwnd = self.hwnd as HWND;
        self.validate()?;
        let fallback = "请先还原窗口，并确认此应用允许调整大小。";
        let (x, y, w, h) = unsafe {
            if IsIconic(hwnd) != 0
                || IsZoomed(hwnd) != 0
                || GetWindowLongW(hwnd, GWL_STYLE) as u32 & WS_THICKFRAME == 0
            {
                return Err(fallback.into());
            }
            let monitor = MonitorFromWindow(hwnd, MONITOR_DEFAULTTONULL);
            let mut info = MONITORINFO {
                cbSize: size_of::<MONITORINFO>() as u32,
                ..Default::default()
            };
            if monitor.is_null() || GetMonitorInfoW(monitor, &mut info) == 0 {
                return Err("目标窗口不在可见显示器内。".into());
            }
            half(info.rcWork, right).ok_or(fallback)?
        };
        self.validate()?;
        if stop() {
            return Err(CANCEL.into());
        }
        // SAFETY: 区域取自目标显示器的工作区。保持窗口前后层次和焦点，不发送自定义消息。
        if unsafe {
            SetWindowPos(
                hwnd,
                null_mut(),
                x,
                y,
                w,
                h,
                SWP_NOACTIVATE | SWP_NOZORDER | SWP_ASYNCWINDOWPOS,
            )
        } == 0
        {
            return Err(fallback.into());
        }
        let end = Instant::now() + Duration::from_secs(2);
        loop {
            if stop() {
                return Err(CANCEL.into());
            }
            self.validate()?;
            let current = self.rect()?;
            if (current.left, current.top, current.right, current.bottom) == (x, y, x + w, y + h) {
                return Ok(
                    json!({"side":if right{"right"}else{"left"},"width":w,"height":h,"position_verified":true}),
                );
            }
            if Instant::now() >= end {
                return Err(
                    "应用未确认半屏布局，可能有最小宽度或比例限制。请检查位置，勿自动重复。".into(),
                );
            }
            thread::sleep(Duration::from_millis(50))
        }
    }
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn fixed_app_paths_and_screen_bounds() {
        for (app, exe) in [
            (Builtin::Calculator, "calc.exe"),
            (Builtin::Notepad, "notepad.exe"),
        ] {
            let path = app.executable().unwrap();
            assert!(path.is_absolute() && path.ends_with(exe));
        }
        let work = RECT {
            left: -1921,
            top: -60,
            right: 0,
            bottom: 1019,
        };
        assert_eq!(half(work, false), Some((-1921, -60, 960, 1079)));
        assert_eq!(half(work, true), Some((-961, -60, 961, 1079)));
        assert!(half(RECT::default(), false).is_none());
    }
}
