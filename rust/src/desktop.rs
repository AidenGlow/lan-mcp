//! 窗口范围由被控端明确选择。始终核对原始窗口身份和控件位置。
#[path = "desktop/selection.rs"]
mod selection;
pub use selection::{LIMIT as WINDOW_LIMIT, Selection};
#[path = "desktop/apps.rs"]
mod apps;
pub use apps::Builtin;
#[path = "desktop/forms.rs"]
mod forms;
#[path = "desktop/interaction.rs"]
mod interaction;
#[path = "desktop/marker.rs"]
mod marker;
pub use forms::{FormText, SearchText};
pub(crate) use interaction::{Binding, Catalog};
#[cfg(test)]
#[path = "desktop/tests.rs"]
pub(crate) mod tests;
use base64::{Engine, engine::general_purpose::STANDARD};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use std::{
    ptr::{null, null_mut},
    sync::{
        Arc,
        atomic::{AtomicBool, Ordering},
        mpsc,
    },
    thread,
    time::{Duration, Instant},
};
use windows_sys::Win32::{
    Foundation::{CloseHandle, FILETIME, HANDLE, HWND, RECT},
    Graphics::{
        Dwm::{DWMWA_CLOAKED, DwmGetWindowAttribute},
        Gdi::*,
    },
    Security::{GetTokenInformation, TOKEN_ELEVATION, TOKEN_QUERY, TokenElevation},
    Storage::Xps::PrintWindow,
    System::{
        Com::{COINIT_MULTITHREADED, CoInitializeEx, CoUninitialize},
        Threading::*,
    },
    UI::WindowsAndMessaging::*,
};
#[derive(Clone, Copy, Debug, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "lowercase")]
pub enum WindowAction {
    Info,
    Minimize,
    Maximize,
    Restore,
    Activate,
    Left,
    Right,
}
#[derive(Clone, Copy, Debug, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "lowercase")]
pub enum Direction {
    Up,
    Down,
}
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Action {
    Locate,
    MovePointer,
    DragSlider(u8),
    FillText(FormText),
    AdjustSlider(i32),
    FillSearch(SearchText),
    Click,
    Scroll(Direction),
    Screenshot,
    Snapshot,
    Window(WindowAction),
}
impl Action {
    pub(crate) const TEXT_LABEL: &'static str = "填写空白表单";
    pub(crate) const SEARCH_LABEL: &'static str = "填写网页搜索框";
    pub fn is_bound(self) -> bool {
        matches!(
            self,
            Self::Click
                | Self::Scroll(_)
                | Self::Locate
                | Self::MovePointer
                | Self::DragSlider(_)
                | Self::FillText(_)
                | Self::AdjustSlider(_)
                | Self::FillSearch(_)
        )
    }
    pub fn is_inspection(self) -> bool {
        matches!(
            self,
            Self::Snapshot | Self::Window(WindowAction::Info) | Self::Locate
        )
    }
    pub fn label(self) -> &'static str {
        match self {
            Self::Locate => "定位控件",
            Self::MovePointer => "指针移到控件",
            Self::FillText(_) => Self::TEXT_LABEL,
            Self::DragSlider(_) => "按比例调节滑块",
            Self::AdjustSlider(_) => "调整滑块",
            Self::FillSearch(_) => Self::SEARCH_LABEL,
            Self::Click => "单次控件点击",
            Self::Scroll(Direction::Up) => "向上滚动一页",
            Self::Scroll(Direction::Down) => "向下滚动一页",
            Self::Screenshot => "单次窗口截图",
            Self::Snapshot => "识别窗口控件",
            Self::Window(WindowAction::Info) => "查看窗口状态",
            Self::Window(WindowAction::Minimize) => "最小化窗口",
            Self::Window(WindowAction::Maximize) => "最大化窗口",
            Self::Window(WindowAction::Restore) => "还原窗口",
            Self::Window(WindowAction::Activate) => "切换到前台",
            Self::Window(WindowAction::Left) => "移到左半屏",
            Self::Window(WindowAction::Right) => "移到右半屏",
        }
    }
}
#[derive(Clone, PartialEq, Eq)]
pub struct Target {
    interaction: bool,
    hwnd: usize,
    pid: u32,
    thread: u32,
    created: u64,
    title: String,
    class: String,
    app: String,
}
struct Handle(HANDLE);
impl Drop for Handle {
    fn drop(&mut self) {
        // SAFETY: 只持有由 OpenProcess 或 OpenProcessToken 返回的句柄。
        unsafe {
            CloseHandle(self.0);
        }
    }
}
pub(crate) const GONE: &str = "窗口已关闭、标题有变化或不再满足共享条件。请在被控端重新选择。";
const BLOCKED: &str = "无法从选定窗口取得有效画面。请还原窗口，或检查应用是否支持窗口截图。";
const CANCEL: &str = "窗口请求已取消。";
const UIA: &str = "选定窗口没有可读取的控件结构。";
fn clean(s: &str, limit: usize) -> String {
    s.chars()
        .filter(|c| !c.is_control() && !matches!(c,'\u{202a}'..='\u{202e}'|'\u{2066}'..='\u{2069}'))
        .take(limit)
        .collect()
}
fn process_info(pid: u32) -> Option<(u64, String)> {
    // SAFETY: 只查询操作系统返回的进程及令牌，拒绝提权的进程。所有输出缓冲区在调用期间存活。
    unsafe {
        let raw = OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, 0, pid);
        if raw.is_null() {
            return None;
        }
        let process = Handle(raw);
        let mut token = null_mut();
        if OpenProcessToken(process.0, TOKEN_QUERY, &mut token) == 0 {
            return None;
        }
        let token = Handle(token);
        let mut elevated = TOKEN_ELEVATION::default();
        let mut len = 0;
        if GetTokenInformation(
            token.0,
            TokenElevation,
            (&mut elevated as *mut TOKEN_ELEVATION).cast(),
            size_of::<TOKEN_ELEVATION>() as u32,
            &mut len,
        ) == 0
            || elevated.TokenIsElevated != 0
        {
            return None;
        }
        let (mut start, mut end, mut kernel, mut user) = (
            FILETIME::default(),
            FILETIME::default(),
            FILETIME::default(),
            FILETIME::default(),
        );
        if GetProcessTimes(process.0, &mut start, &mut end, &mut kernel, &mut user) == 0 {
            return None;
        }
        let mut name = [0u16; 2048];
        len = name.len() as u32;
        if QueryFullProcessImageNameW(process.0, 0, name.as_mut_ptr(), &mut len) == 0 {
            return None;
        }
        let path = String::from_utf16_lossy(&name[..len as usize]);
        let app = path.rsplit('\\').next()?.to_ascii_lowercase();
        if matches!(
            app.as_str(),
            "credentialuibroker.exe"
                | "consent.exe"
                | "logonui.exe"
                | "winlogon.exe"
                | "lockapp.exe"
                | "keepass.exe"
                | "keepassxc.exe"
                | "1password.exe"
                | "bitwarden.exe"
                | "shellexperiencehost.exe"
                | "mstsc.exe"
                | "taskmgr.exe"
        ) {
            return None;
        }
        Some((
            ((start.dwHighDateTime as u64) << 32) | start.dwLowDateTime as u64,
            app,
        ))
    }
}
fn at(h: HWND) -> Option<Target> {
    // SAFETY: 仅对顶层窗口执行只读检查。任何身份检查失败都关闭该入口。
    unsafe {
        let mut pid = 0;
        let thread = GetWindowThreadProcessId(h, &mut pid);
        if thread == 0
            || pid == 0
            || pid == GetCurrentProcessId()
            || IsWindowVisible(h) == 0
            || h == GetShellWindow()
            || h == GetDesktopWindow()
            || !GetWindow(h, GW_OWNER).is_null()
            || GetAncestor(h, GA_ROOT) != h
            || GetWindowLongW(h, GWL_EXSTYLE) as u32 & WS_EX_TOOLWINDOW != 0
        {
            return None;
        }
        let mut cloak = 0u32;
        if DwmGetWindowAttribute(h, DWMWA_CLOAKED as u32, (&mut cloak as *mut u32).cast(), 4) >= 0
            && cloak != 0
        {
            return None;
        }
        let mut protection = 0;
        if GetWindowDisplayAffinity(h, &mut protection) != 0 && protection != WDA_NONE {
            return None;
        }
        let mut text = [0u16; 1024];
        let n = GetWindowTextW(h, text.as_mut_ptr(), text.len() as i32);
        if n < 1 || n as usize >= text.len() - 1 {
            return None;
        }
        let title = String::from_utf16_lossy(&text[..n as usize]);
        if title.trim().is_empty() {
            return None;
        }
        let mut buf = [0u16; 256];
        let len = GetClassNameW(h, buf.as_mut_ptr(), buf.len() as i32);
        if len < 1 {
            return None;
        }
        let class = String::from_utf16_lossy(&buf[..len as usize]);
        if matches!(
            class.as_str(),
            "Shell_TrayWnd" | "Progman" | "WorkerW" | "#32770"
        ) {
            return None;
        }
        let (created, app) = process_info(pid)?;
        Some(Target {
            interaction: false,
            hwnd: h as usize,
            pid,
            thread,
            created,
            title,
            class,
            app,
        })
    }
}
/// 只由被控端用户点击选择窗口时调用。列表及进程细节留在本机。
pub fn choices() -> Vec<Target> {
    unsafe extern "system" fn visit(hwnd: HWND, param: isize) -> i32 {
        // SAFETY: EnumWindows 同步回调，指针指向调用栈上独占的结果列表。
        let list = unsafe { &mut *(param as *mut Vec<Target>) };
        if let Some(target) = at(hwnd) {
            list.push(target)
        }
        i32::from(list.len() < 64)
    }
    let mut list = vec![];
    // SAFETY: 回调不保留列表指针。
    unsafe {
        EnumWindows(Some(visit), (&mut list as *mut Vec<Target>) as isize);
    }
    list
}

#[cfg(test)]
#[allow(dead_code)] // 仅 tests/local_codex.rs 的隔离浏览器联调用到。
pub fn owned_browser(pid: u32, token: &str) -> Option<Target> {
    if !crate::jobs::valid_id(token) || pid == 0 {
        return None;
    }
    struct Owned {
        pid: u32,
        title: String,
        target: Option<Target>,
    }
    unsafe extern "system" fn find(hwnd: HWND, param: isize) -> i32 {
        // SAFETY: 只读取本轮测试子进程的窗口，标题必须包含本轮随机标记。
        let owned = unsafe { &mut *(param as *mut Owned) };
        let mut pid = 0;
        unsafe {
            GetWindowThreadProcessId(hwnd, &mut pid);
        }
        if pid == owned.pid
            && let Some(t) = at(hwnd)
            && matches!(t.app.as_str(), "chrome.exe" | "msedge.exe")
            && t.title.contains(&owned.title)
        {
            owned.target = Some(t);
            return 0;
        }
        1
    }
    let mut owned = Owned {
        pid,
        title: format!("MCP UI test {token}"),
        target: None,
    };
    // SAFETY: EnumWindows 是同步调用，owned 在返回前一直存活。
    unsafe {
        EnumWindows(Some(find), (&mut owned as *mut Owned) as isize);
    }
    owned.target
}
#[cfg(test)]
#[allow(dead_code)] // 仅 tests/local_codex.rs 的隔离浏览器联调用到。
pub fn close_owned_browser(t: &Target, pid: u32, token: &str) {
    if crate::jobs::valid_id(token)
        && t.pid == pid
        && t.title.contains(&format!("MCP UI test {token}"))
        && matches!(t.app.as_str(), "chrome.exe" | "msedge.exe")
        && t.validate().is_ok()
    {
        // SAFETY: 仅请求关闭本轮测试用独立浏览器窗口。
        unsafe {
            PostMessageW(t.hwnd as HWND, WM_CLOSE, 0, 0);
        }
    }
}
impl Target {
    pub(crate) fn supports_inspection(&self) -> bool {
        interaction::eligible(&self.app, &self.class)
    }
    pub(crate) fn browser_search(&self) -> bool {
        self.interactive() && forms::web_search(&self.app)
    }
    pub fn interactive(&self) -> bool {
        self.interaction
    }
    pub fn allow_interaction(&mut self, enable: bool) -> Result<(), String> {
        if enable && !interaction::eligible(&self.app, &self.class) {
            return Err("此窗口只支持查看。系统界面、终端及受保护的应用不开放控件交互。".into());
        }
        self.interaction = enable;
        Ok(())
    }
    pub fn same_window(&self, other: &Target) -> bool {
        self.hwnd == other.hwnd
            && self.pid == other.pid
            && self.thread == other.thread
            && self.created == other.created
            && self.title == other.title
            && self.class == other.class
            && self.app == other.app
    }
    pub fn label(&self) -> String {
        format!("{}  ·  {}", clean(&self.app, 32), clean(&self.title, 96))
    }
    pub fn validate(&self) -> Result<(), String> {
        if at(self.hwnd as HWND).is_some_and(|t| self.same_window(&t)) {
            Ok(())
        } else {
            Err(GONE.into())
        }
    }
    fn rect(&self) -> Result<RECT, String> {
        let mut r = RECT::default();
        // SAFETY: r 是有效的输出缓冲区。
        if unsafe { GetWindowRect(self.hwnd as HWND, &mut r) } == 0
            || r.right <= r.left
            || r.bottom <= r.top
        {
            return Err(GONE.into());
        }
        Ok(r)
    }
    pub(crate) fn perform(
        &self,
        action: Action,
        binding: Option<Binding>,
        cancelled: Arc<AtomicBool>,
    ) -> Result<(Value, Option<Catalog>), String> {
        let cancel = || cancelled.load(Ordering::Acquire);
        self.validate()?;
        if cancel() {
            return Err(CANCEL.into());
        }
        if let Action::Window(op) = action {
            return self.change(op, &cancel).map(|v| (v, None));
        }
        if unsafe { IsIconic(self.hwnd as HWND) } != 0 {
            return Err("请先在被控端还原该窗口。".into());
        }
        // PrintWindow 和第三方 UIA 提供程序可能不返回。全局只允许一个在途读取，超时后丢弃结果。
        static BUSY: AtomicBool = AtomicBool::new(false);
        if BUSY.swap(true, Ordering::AcqRel) {
            return Err("上一次窗口读取仍在等待应用响应。".into());
        }
        let (tx, rx) = mpsc::sync_channel(1);
        let target = self.clone();
        let deadline = Instant::now() + Duration::from_secs(7);
        let stopped = std::sync::Arc::new(AtomicBool::new(false));
        let flag = stopped.clone();
        let revoked = cancelled.clone();
        let gesture = action.is_bound() && !action.is_inspection();
        let started = thread::Builder::new()
            .name("single-window".into())
            .spawn(move || {
                let stop = || {
                    flag.load(Ordering::Acquire)
                        || revoked.load(Ordering::Acquire)
                        || Instant::now() >= deadline
                };
                let result = target.validate().and_then(|_| {
                    if stop() {
                        return Err(CANCEL.into());
                    }
                    let rect = target.rect()?;
                    match action {
                        Action::Screenshot => {
                            picture(target.hwnd as HWND, rect, &stop).map(|v| (v, None))
                        }
                        Action::Snapshot => interaction::controls(&target, rect, None, &stop),
                        op if op.is_bound() => {
                            let selected = binding.as_ref().ok_or(CANCEL)?;
                            interaction::controls(&target, rect, Some((selected, action)), &stop)
                        }
                        _ => Err(CANCEL.into()),
                    }
                });
                BUSY.store(false, Ordering::Release);
                let _ = tx.send(result);
            });
        if started.is_err() {
            BUSY.store(false, Ordering::Release);
            return Err("无法创建窗口读取线程。".into());
        }
        loop {
            if cancel() || Instant::now() >= deadline {
                stopped.store(true, Ordering::Release);
                return Err(if gesture {
                    "窗口操作超时或已取消。若已发出操作，结果可能未知，请在被控端核实，勿重复操作。"
                } else {
                    "窗口读取已取消或超时。"
                }
                .into());
            }
            match rx.recv_timeout(Duration::from_millis(60)) {
                Ok(result) => {
                    if !gesture {
                        self.validate()?;
                    }
                    return result;
                }
                Err(mpsc::RecvTimeoutError::Timeout) => continue,
                Err(_) => return Err(GONE.into()),
            }
        }
    }
    fn change(&self, op: WindowAction, cancel: &dyn Fn() -> bool) -> Result<Value, String> {
        use WindowAction::*;
        let h = self.hwnd as HWND;
        if matches!(op, Left | Right) {
            return self.arrange(op == Right, cancel);
        }
        if op == Activate {
            self.validate()?;
            if cancel() {
                return Err(CANCEL.into());
            }
            // SAFETY: 只对原始已授权窗口调用标准前台请求。系统拒绝时不模拟输入或绕过焦点策略。
            unsafe {
                if IsIconic(h) != 0 {
                    return Err("该窗口已最小化，请先调用 Window.restore。".into());
                }
                if GetForegroundWindow() != h && SetForegroundWindow(h) == 0 {
                    return Err(
                        "Windows 未允许应用切换到前台。仍可通过窗口编号进行后台操作。".into(),
                    );
                }
            }
        }
        let expected = match op {
            Info | Activate => None,
            Left | Right => unreachable!(),
            Minimize => Some((SW_SHOWMINNOACTIVE, "minimized")),
            Maximize => Some((SW_MAXIMIZE, "maximized")),
            Restore => Some((SW_RESTORE, "normal")),
        };
        if let Some((how, _)) = expected {
            self.validate()?;
            if cancel() {
                return Err(CANCEL.into());
            }
            // SAFETY: 只对本次配对已授权的原始窗口请求显示状态，禁止关闭、输入或任意消息。
            if unsafe { ShowWindowAsync(h, how) } == 0 {
                return Err("应用没有接受窗口操作。".into());
            }
        }
        let deadline = Instant::now() + Duration::from_secs(2);
        loop {
            if cancel() {
                return Err(CANCEL.into());
            }
            self.validate()?;
            let r = self.rect()?;
            let state = unsafe {
                if IsIconic(h) != 0 {
                    "minimized"
                } else if IsZoomed(h) != 0 {
                    "maximized"
                } else {
                    "normal"
                }
            };
            let foreground = unsafe { GetForegroundWindow() == h };
            if expected.is_none_or(|(_, desired)| desired == state)
                && (op != Activate || foreground)
            {
                return Ok(
                    json!({"state":state,"width":r.right-r.left,"height":r.bottom-r.top, "foreground":foreground}),
                );
            }
            if Instant::now() >= deadline {
                return Err("未能确认窗口是否已改变，请在被控端核对。".into());
            }
            thread::sleep(Duration::from_millis(50))
        }
    }
    #[cfg(test)]
    #[allow(dead_code)] // 由 tests/local_codex.rs 调用。
    pub fn test_foreground(&self) -> bool {
        // SAFETY: 仅比较测试窗口句柄，不改变前台。
        unsafe { GetForegroundWindow() == self.hwnd as HWND }
    }
    #[cfg(test)]
    pub fn fixture() -> Self {
        Self::sample("sample.exe", "演示文档")
    }
    #[cfg(test)]
    pub fn sample(app: &str, title: &str) -> Self {
        Self {
            interaction: false,
            hwnd: 0,
            pid: 0,
            thread: 0,
            created: 0,
            title: title.into(),
            class: "Test".into(),
            app: app.into(),
        }
    }
}

fn picture(h: HWND, rect: RECT, stop: &dyn Fn() -> bool) -> Result<Value, String> {
    let (w, hgt) = (rect.right - rect.left, rect.bottom - rect.top);
    if !(4..=8192).contains(&w) || !(4..=8192).contains(&hgt) || w * hgt > 16_000_000 {
        return Err(BLOCKED.into());
    }
    // SAFETY: 只用窗口自己的 PrintWindow 输出。无桌面位图或剪贴板回退。顶向下 32 位 DIB 行长为 4*w。
    unsafe {
        let dc = CreateCompatibleDC(null_mut());
        if dc.is_null() {
            return Err(BLOCKED.into());
        }
        let layout = BITMAPINFO {
            bmiHeader: BITMAPINFOHEADER {
                biSize: size_of::<BITMAPINFOHEADER>() as u32,
                biWidth: w,
                biHeight: -hgt,
                biPlanes: 1,
                biBitCount: 32,
                biCompression: BI_RGB,
                ..Default::default()
            },
            ..Default::default()
        };
        let mut bits = null_mut();
        let image = CreateDIBSection(dc, &layout, DIB_RGB_COLORS, &mut bits, null_mut(), 0);
        if image.is_null() || bits.is_null() {
            if !image.is_null() {
                DeleteObject(image);
            }
            DeleteDC(dc);
            return Err(BLOCKED.into());
        }
        let old = SelectObject(dc, image);
        let len = (w * hgt * 4) as usize;
        std::ptr::write_bytes(bits.cast::<u8>(), 0, len);
        let ok = !old.is_null() && !stop() && PrintWindow(h, dc, 2) != 0 && GdiFlush() != 0;
        let data =
            (ok && !stop()).then(|| std::slice::from_raw_parts(bits.cast::<u8>(), len).to_vec());
        SelectObject(dc, old);
        DeleteObject(image);
        DeleteDC(dc);
        encode(&data.ok_or(BLOCKED)?, w as usize, hgt as usize, stop)
    }
}

pub(crate) fn encode(
    bgra: &[u8],
    width: usize,
    height: usize,
    stop: &dyn Fn() -> bool,
) -> Result<Value, String> {
    if width == 0
        || height == 0
        || bgra.len() != width * height * 4
        || bgra.as_chunks::<4>().0.iter().all(|p| p[..3] == bgra[..3])
    {
        return Err(BLOCKED.into());
    }
    for max_edge in [1600, 1100, 800, 600] {
        if stop() {
            return Err(CANCEL.into());
        }
        let scale = (width.max(height) as f64 / max_edge as f64).max(1.0);
        let w = ((width as f64 / scale) as usize).max(1);
        let h = ((height as f64 / scale) as usize).max(1);
        let mut rgb = Vec::with_capacity(w * h * 3);
        for y in 0..h {
            for x in 0..w {
                let pos = ((y * height / h) * width + x * width / w) * 4;
                rgb.extend_from_slice(&[bgra[pos + 2], bgra[pos + 1], bgra[pos]]);
            }
        }
        let mut data = Vec::new();
        {
            let mut encoder = png::Encoder::new(&mut data, w as u32, h as u32);
            encoder.set_color(png::ColorType::Rgb);
            encoder.set_depth(png::BitDepth::Eight);
            encoder.set_compression(png::Compression::Fast);
            let mut writer = encoder.write_header().map_err(|_| BLOCKED)?;
            writer.write_image_data(&rgb).map_err(|_| BLOCKED)?;
            writer.finish().map_err(|_| BLOCKED)?;
        }
        if data.len() <= 1_200_000 {
            return Ok(
                json!({"width":w,"height":h,"source_width":width,"source_height":height,"png_base64":STANDARD.encode(data)}),
            );
        }
    }
    Err("截图过大，请缩小目标窗口。".into())
}

/// 主控端只交付本程序生成的有界、单帧 RGB 图片。丢弃损坏内容和声明尺寸不一致的回复。
pub fn valid_picture(text: &str, meta: &Value) -> bool {
    if text.len() > 1_600_000 {
        return false;
    }
    let Ok(bytes) = STANDARD.decode(text) else {
        return false;
    };
    let mut decoder = png::Decoder::new(std::io::Cursor::new(bytes));
    decoder.set_limits(png::Limits {
        bytes: 12 * 1024 * 1024,
    });
    let Ok(mut reader) = decoder.read_info() else {
        return false;
    };
    let info = reader.info();
    if !(1..=1600).contains(&info.width)
        || !(1..=1600).contains(&info.height)
        || meta["width"] != info.width
        || meta["height"] != info.height
        || info.animation_control.is_some()
        || info.interlaced
        || info.color_type != png::ColorType::Rgb
        || info.bit_depth != png::BitDepth::Eight
    {
        return false;
    }
    let mut data = vec![0; info.width as usize * info.height as usize * 3];
    reader.next_frame(&mut data).is_ok() && reader.finish().is_ok()
}

fn role(ty: i32) -> Option<(&'static str, bool, bool)> {
    Some(match ty {
        50000 => ("button", true, true),
        50002 => ("checkbox", true, true),
        50003 => ("combobox", false, false),
        50004 => ("edit", false, false),
        50005 => ("link", true, false),
        50006 => ("image", false, false),
        50007 => ("list_item", false, true),
        50008 => ("list", false, true),
        50009 => ("menu", true, true),
        50010 => ("menu_bar", true, true),
        50011 => ("menu_item", true, true),
        50012 => ("progress", false, false),
        50013 => ("radio", true, false),
        50014 => ("scroll", false, false),
        50015 => ("slider", false, false),
        50018 => ("tabs", false, true),
        50019 => ("tab", true, true),
        50020 => ("text", false, false),
        50021 => ("toolbar", true, true),
        50023 => ("tree", false, true),
        50024 => ("tree_item", false, true),
        50030 => ("document", false, false),
        50031 => ("split_button", true, true),
        50032 => return None,
        50033 => ("pane", false, true),
        _ => ("control", false, true),
    })
}
