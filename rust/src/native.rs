//! Win32 外壳。窗口过程只负责绘制和投递动作，不持有应用指针，不在回调里操作网络状态。
use crate::common::wide;
use std::{
    ffi::OsString,
    os::windows::ffi::OsStringExt,
    path::PathBuf,
    ptr::{null, null_mut},
};
use windows_sys::{
    Win32::{
        Foundation::*,
        Graphics::Gdi::*,
        System::{Com::*, LibraryLoader::GetModuleHandleW, SystemServices::*},
        UI::{Controls::*, HiDpi::*, Input::KeyboardAndMouse::*, Shell::*, WindowsAndMessaging::*},
    },
    core::w,
};
#[cfg(test)]
mod check;
#[cfg(test)]
mod icon_file;

mod art;
mod glyph;
mod paint;
mod typeface;
mod widgets;
pub use glyph::Icon;
use paint::{Palette, Surface, gdi};
use std::{
    cell::{Cell, RefCell},
    rc::Rc,
};
use widgets::{Frame, Role, Widget, paint_window, subclass};
use windows_sys::Win32::Graphics::Dwm::*;

pub const WIDTH: i32 = 732;
pub const HEIGHT: i32 = 564;
pub const CLOSE: i32 = 9100;
pub const DPI_CHANGE: i32 = 9101;
pub const ACTIVATED: i32 = 9102;
pub const TICK: i32 = 9103;
pub const THEME: i32 = 9104;
const MINIMIZE: i32 = 9105;
const PICK: i32 = 9106;
const ACTION: u32 = WM_APP + 17;
const STYLE: u32 = WS_CAPTION | WS_MINIMIZEBOX | WS_SYSMENU | WS_CLIPCHILDREN;
pub const NORMAL: isize = 0;
pub const BODY: isize = 1;
pub const NOTE: isize = 2;
pub const GOOD: isize = 3;
pub const ACCENT: isize = 4;
pub const STATUS: isize = 7;
pub const ERROR: isize = 8;
pub const DIGITS: isize = 9;
pub const PATH: isize = 10;
pub const COUNTDOWN: isize = 11;
pub const MAIN: isize = 20;
pub const SOFTBUTTON: isize = 21;
pub const DANGER: isize = 22;
pub const NAV: isize = 23;
pub const ACTIVE: isize = 24;
pub const QUIET: isize = 25;
pub const ADDRESS: isize = 26;
pub const ACTION_ICON: isize = 27;
pub const SHELL_ICON: isize = 28;
pub const LIST_ICON: isize = 29;
pub const EDIT: isize = 30;
pub const CREAM: isize = 31;
pub const MINT: isize = 32;
pub const TRACK: isize = 33;
pub const WARNING: isize = 34;
pub const BACK: i32 = 9107;
const CLASS: windows_sys::core::PCWSTR = w!("LanMcpNativeV2");
const FONT: windows_sys::core::PCWSTR = w!("Microsoft YaHei UI");
const LATIN: windows_sys::core::PCWSTR = w!("Segoe UI");

thread_local! {
    // UI 线程只创建一个顶层窗口。已发布页面为只读快照，重入绘制时不会借用 App。
    static PAGE:RefCell<Option<Rc<Frame>>>= const {RefCell::new(None)};
    static HOVER:Cell<usize>=const {Cell::new(0)};
}
fn visible_frame() -> Option<Rc<Frame>> {
    PAGE.with(|p| p.borrow().clone())
}

fn px(n: i32, dpi: u32) -> i32 {
    ((n as i64 * dpi as i64 + 48) / 96) as i32
}
fn frame(native: u32, work: RECT) -> (u32, i32, i32) {
    let by_width = (work.right - work.left - 6).max(1) * 96 / WIDTH;
    let by_height = (work.bottom - work.top - 6).max(1) * 96 / HEIGHT;
    let effective = native.min(by_width.min(by_height).max(64) as u32);
    (effective, px(WIDTH, effective), px(HEIGHT, effective))
}
fn scale(h: HWND) -> u32 {
    // SAFETY: 主窗口的用户数据仅保存内容区缩放值，不保存指针。
    unsafe {
        let dpi = GetWindowLongPtrW(h, GWLP_USERDATA) as u32;
        if dpi == 0 {
            GetDpiForWindow(h).max(96)
        } else {
            dpi
        }
    }
}
fn resize(h: HWND, native: u32, rect: RECT) {
    unsafe {
        let mut mon = MONITORINFO {
            cbSize: size_of::<MONITORINFO>() as u32,
            ..Default::default()
        };
        if GetMonitorInfoW(MonitorFromRect(&rect, MONITOR_DEFAULTTONEAREST), &mut mon) == 0 {
            return;
        }
        let area = mon.rcWork;
        let (dpi, width, height) = frame(native, area);
        let x = rect.left.min(area.right - width).max(area.left);
        let y = rect.top.min(area.bottom - height).max(area.top);
        SetWindowLongPtrW(h, GWLP_USERDATA, dpi as isize);
        SetWindowPos(
            h,
            null_mut(),
            x,
            y,
            width,
            height,
            SWP_NOACTIVATE | SWP_NOZORDER,
        );
        PostMessageW(h, ACTION, DPI_CHANGE as usize, 0);
    }
}
fn read_text(h: HWND) -> String {
    if h.is_null() {
        return String::new();
    }
    // SAFETY: Win32 返回拷贝长度而不是宣称长度。为 NUL 预留一位。
    unsafe {
        let mut buf = vec![0u16; GetWindowTextLengthW(h).clamp(0, 4096) as usize + 1];
        let n = GetWindowTextW(h, buf.as_mut_ptr(), buf.len() as i32).max(0) as usize;
        String::from_utf16_lossy(&buf[..n])
    }
}
fn input_at(x: i32, y: i32) -> Option<HWND> {
    let f = visible_frame()?;
    f.fields.iter().find_map(|&(handle, b)| {
        let [l, t, w, h] = b.map(|n| px(n, f.surface.dpi));
        (x >= l
            && x < l + w
            && y >= t
            && y < t + h
            && unsafe { IsWindowEnabled(handle as HWND) != 0 })
        .then_some(handle as HWND)
    })
}
unsafe extern "system" fn wndproc(h: HWND, msg: u32, wp: WPARAM, lp: LPARAM) -> LRESULT {
    // SAFETY: 消息参数只按相应的 Win32 类型读取。异步事件只传递整数。
    unsafe {
        match msg {
            WM_NCCALCSIZE if wp != 0 => 0,
            WM_NCHITTEST => {
                let mut pt = POINT {
                    x: (lp as i16) as i32,
                    y: ((lp >> 16) as i16) as i32,
                };
                ScreenToClient(h, &mut pt);
                let dpi = scale(h);
                let child = ChildWindowFromPointEx(h, pt, CWP_SKIPINVISIBLE);
                let draggable = child == h
                    || visible_frame().is_some_and(|f| {
                        f.widgets
                            .get(&(child as usize))
                            .is_some_and(|v| matches!(v.role, Role::Label | Role::Center))
                    });
                if pt.y < px(80, dpi) && draggable {
                    HTCAPTION as isize
                } else {
                    HTCLIENT as isize
                }
            }
            WM_ERASEBKGND => 1,
            // 点击输入框圆角和内边距时也能放置光标。
            WM_LBUTTONDOWN => {
                let (x, y) = (lp as i16 as i32, (lp >> 16) as i16 as i32);
                if let Some(field) = input_at(x, y) {
                    let mut pt = POINT { x, y };
                    ClientToScreen(h, &mut pt);
                    ScreenToClient(field, &mut pt);
                    SetFocus(field);
                    let at = SendMessageW(field, EM_CHARFROMPOS, 0, pt.x.max(0) as isize) & 0xffff;
                    SendMessageW(field, EM_SETSEL, at as usize, at);
                }
                0
            }
            WM_SETCURSOR if wp == h as usize => {
                let mut pt = POINT::default();
                GetCursorPos(&mut pt);
                ScreenToClient(h, &mut pt);
                if input_at(pt.x, pt.y).is_some() {
                    SetCursor(LoadCursorW(null_mut(), IDC_IBEAM));
                    1
                } else {
                    DefWindowProcW(h, msg, wp, lp)
                }
            }
            WM_PAINT | WM_PRINTCLIENT => {
                let mut ps = PAINTSTRUCT::default();
                let dc = if msg == WM_PAINT {
                    BeginPaint(h, &mut ps)
                } else {
                    wp as HDC
                };
                if let Some(frame) = visible_frame() {
                    paint_window(&frame, dc);
                }
                if msg == WM_PAINT {
                    EndPaint(h, &ps);
                }
                0
            }
            WM_CTLCOLOREDIT | WM_CTLCOLORSTATIC | WM_CTLCOLORBTN => {
                let dc = wp as HDC;
                let p = visible_frame()
                    .map(|page| page.surface.p)
                    .unwrap_or_else(|| Palette::new(false));
                let enabled = IsWindowEnabled(lp as HWND) != 0;
                let bg = gdi(if enabled { p.field } else { p.disabled });
                SetTextColor(dc, gdi(if enabled { p.ink } else { p.subtle }));
                SetBkColor(dc, bg);
                SetDCBrushColor(dc, bg);
                GetStockObject(DC_BRUSH) as isize
            }
            WM_COMMAND => {
                let id = (wp & 0xffff) as i32;
                if wp >> 16 == BN_CLICKED as usize && lp != 0 && id > 2 {
                    if id == MINIMIZE {
                        ShowWindow(h, SW_MINIMIZE);
                    } else {
                        PostMessageW(h, ACTION, id as usize, 0);
                    }
                }
                0
            }
            WM_DPICHANGED if lp != 0 => {
                resize(h, (wp & 0xffff) as u32, *(lp as *const RECT));
                0
            }
            WM_DISPLAYCHANGE | WM_SETTINGCHANGE if IsIconic(h) == 0 => {
                let mut rect = RECT::default();
                if GetWindowRect(h, &mut rect) != 0 {
                    resize(h, GetDpiForWindow(h), rect);
                }
                0
            }
            WM_ACTIVATE if (wp & 0xffff) != 0 => {
                PostMessageW(h, ACTION, ACTIVATED as usize, 0);
                0
            }
            WM_CLOSE => {
                PostMessageW(h, ACTION, CLOSE as usize, 0);
                0
            }
            _ => DefWindowProcW(h, msg, wp, lp),
        }
    }
}

#[derive(Clone, Copy)]
pub enum Font {
    Small,
    Text,
    Strong,
    Heading,
    Brand,
    Code,
    Print,
    SmallBold,
    Latin,
    Hero,
    Metric,
    Fingerprint,
}
pub type Box4 = [i32; 4];
pub struct Window {
    h: HWND,
    dpi: u32,
    children: Vec<HWND>,
    fonts: Vec<HFONT>,
    com: bool,
    shown: bool,
    base: Surface,
    layout: Rc<Frame>,
    selector: i32,
    items: RefCell<Vec<String>>,
    tip: HWND,
    tip_text: Vec<Vec<u16>>,
}
impl Window {
    pub fn new() -> Result<Self, String> {
        // SAFETY: 所有窗口只在调用线程创建和销毁，类名与回调在进程期保持有效。
        unsafe {
            let inst = GetModuleHandleW(null());
            let class = WNDCLASSW {
                lpfnWndProc: Some(wndproc),
                hInstance: inst,
                lpszClassName: CLASS,
                hIcon: LoadIconW(inst, 1usize as _),
                hCursor: LoadCursorW(null_mut(), IDC_ARROW),
                ..Default::default()
            };
            if RegisterClassW(&class) == 0 && GetLastError() != ERROR_CLASS_ALREADY_EXISTS {
                return Err("窗口类初始化失败。".into());
            }
            let native = GetDpiForSystem().max(96);
            let mut work = RECT {
                right: GetSystemMetrics(SM_CXSCREEN),
                bottom: GetSystemMetrics(SM_CYSCREEN),
                ..Default::default()
            };
            SystemParametersInfoW(SPI_GETWORKAREA, 0, (&mut work as *mut RECT).cast(), 0);
            let (dpi, w, h) = frame(native, work);
            let x = (work.left + work.right - w) / 2;
            let y = ((work.top + work.bottom - h) / 2).max(work.top);
            let h = CreateWindowExW(
                0,
                CLASS,
                w!("远控 MCP"),
                STYLE,
                x,
                y,
                w,
                h,
                null_mut(),
                null_mut(),
                inst,
                null(),
            );
            if h.is_null() {
                return Err("窗口无法打开。".into());
            }
            SetWindowLongPtrW(h, GWLP_USERDATA, dpi as isize);
            let com = CoInitializeEx(null(), COINIT_APARTMENTTHREADED as u32) >= 0;
            SetWindowPos(
                h,
                null_mut(),
                0,
                0,
                0,
                0,
                SWP_NOMOVE | SWP_NOSIZE | SWP_NOZORDER | SWP_NOACTIVATE | SWP_FRAMECHANGED,
            );
            let base = Surface::backdrop(dpi, false);
            let mut app = Self {
                layout: Rc::new(Frame::new(Surface::new(0, 0, dpi, base.p))),
                base,
                selector: 0,
                items: RefCell::new(vec![]),
                tip: null_mut(),
                tip_text: Vec::new(),
                h,
                dpi,
                children: vec![],
                fonts: vec![],
                com,
                shown: false,
            };
            app.update_fonts();
            SetTimer(h, 1, 120, None);
            Ok(app)
        }
    }
    fn update_fonts(&mut self) {
        // SAFETY: 只在当前页面控件已销毁时删除字体。所有权保留至下一次更换或窗口关闭。
        unsafe {
            for f in self.fonts.drain(..) {
                DeleteObject(f);
            }
            for (size, weight, face) in [
                (13, 400, FONT),
                (15, 400, FONT),
                (15, 600, FONT),
                (18, 600, FONT),
                (16, 650, FONT),
                (46, 600, LATIN),
                (26, 600, w!("Consolas")),
                (13, 600, FONT),
                (15, 500, LATIN),
                (26, 700, FONT),
                (18, 650, FONT),
                (16, 400, w!("Consolas")),
            ] {
                self.fonts.push(CreateFontW(
                    -px(size, self.dpi),
                    0,
                    0,
                    0,
                    weight,
                    0,
                    0,
                    0,
                    DEFAULT_CHARSET as u32,
                    0,
                    0,
                    CLEARTYPE_QUALITY as u32,
                    0,
                    face,
                ));
            }
        }
    }
    pub fn show(&mut self) {
        self.shown = true;
        // SAFETY: 仅显示本进程的主窗口。
        unsafe {
            ShowWindow(self.h, SW_SHOWNORMAL);
            UpdateWindow(self.h);
        }
    }
    pub fn notify(&self) {
        unsafe {
            FlashWindow(self.h, 1);
        }
    }
    fn layer(&mut self) -> &mut Frame {
        Rc::get_mut(&mut self.layout).expect("页面仅在 begin 到 finish 之间构建")
    }
    pub fn dark(&self) -> bool {
        self.base.p.dark
    }
    pub fn flip_theme(&mut self) {
        self.base = Surface::backdrop(self.dpi, !self.dark());
    }
    pub fn begin(&mut self) {
        // SAFETY: 子控件的生命周期只覆盖一页，重排时释放所有旧控件后更换字体。
        unsafe {
            self.shown = IsWindowVisible(self.h) != 0;
            if self.shown {
                SendMessageW(self.h, WM_SETREDRAW, 0, 0);
            }
            if !self.tip.is_null() {
                DestroyWindow(self.tip);
            }
            self.tip_text.clear();
            for child in self.children.drain(..) {
                DestroyWindow(child);
            }
            self.items.borrow_mut().clear();
            self.selector = 0;
            HOVER.set(0);
            PAGE.with(|p| p.borrow_mut().take());
            let dpi = scale(self.h);
            if dpi != 0 && dpi != self.dpi {
                self.dpi = dpi;
                self.update_fonts();
                self.base = Surface::backdrop(dpi, self.dark());
            }
            self.layout = Rc::new(Frame::new(self.base.clone()));
            self.layer().caption_font = self.fonts[Font::Small as usize];
            self.tip = CreateWindowExW(
                WS_EX_TOPMOST,
                TOOLTIPS_CLASSW,
                null(),
                WS_POPUP | TTS_ALWAYSTIP | TTS_NOPREFIX,
                0,
                0,
                0,
                0,
                self.h,
                null_mut(),
                GetModuleHandleW(null()),
                null(),
            );
            if !self.tip.is_null() {
                SendMessageW(self.tip, TTM_SETMAXTIPWIDTH, 0, px(420, dpi) as isize);
            }
            // 在旧版 Windows 上不支持的 DWM 外观选项会被忽略。
            for (item, value) in [
                (DWMWA_WINDOW_CORNER_PREFERENCE, 2u32),
                (DWMWA_USE_IMMERSIVE_DARK_MODE, self.dark() as u32),
                (
                    DWMWA_BORDER_COLOR,
                    gdi(self.base.p.pick(0x94aba1, 0x263f36)),
                ),
            ] {
                DwmSetWindowAttribute(self.h, item as u32, (&value as *const u32).cast(), 4);
            }
        }
    }
    pub fn finish(&self) {
        PAGE.with(|p| {
            p.replace(Some(Rc::clone(&self.layout)));
        });
        unsafe {
            if self.shown {
                SendMessageW(self.h, WM_SETREDRAW, 1, 0);
            }
            RedrawWindow(
                self.h,
                null(),
                null_mut(),
                RDW_INVALIDATE | RDW_ALLCHILDREN | RDW_UPDATENOW,
            );
        }
    }
    pub fn card(&mut self, b: Box4, soft: bool) {
        let s = &mut self.layer().surface;
        let p = s.p;
        let color = if soft {
            p.pick(0xf5f8f6, 0x2d4a40)
        } else {
            p.pick(0xfdfefd, 0x233f36)
        };
        s.card(b, color, if soft { 0.73 } else { 0.925 });
    }
    pub fn rule(&mut self, x: i32, y: i32, w: i32) {
        self.layer().surface.rule(x, y, w)
    }
    pub fn icon(&mut self, icon: Icon, x: i32, y: i32, size: i32, tone: isize) {
        let s = &mut self.layer().surface;
        s.icon(
            icon,
            x as f32,
            y as f32,
            size as f32,
            widgets::color(s.p, tone),
        );
    }
    pub fn matrix(&mut self, client: bool) {
        self.layer().surface.mosaic(98.5, 245., 122., client);
    }
    pub fn titlebar(&mut self) {
        self.label(0, "远控 MCP", [114, 24, 120, 34], Font::Brand, NORMAL);
        let (caption, icon) = if self.dark() {
            ("切换至浅色", Icon::Sun)
        } else {
            ("切换至深色", Icon::Moon)
        };
        self.button(THEME, caption, [537, 23, 36, 36], SHELL_ICON, icon);
        self.button(
            MINIMIZE,
            "最小化",
            [580, 23, 36, 36],
            SHELL_ICON,
            Icon::Minus,
        );
        self.button(CLOSE, "关闭", [622, 23, 36, 36], SHELL_ICON, Icon::Close);
    }
    fn hint(&mut self, h: HWND, text: &str) {
        if text.is_empty() || self.tip.is_null() {
            return;
        }
        let mut label = wide(text);
        let desc = TTTOOLINFOW {
            cbSize: size_of::<TTTOOLINFOW>() as u32,
            uFlags: TTF_IDISHWND | TTF_SUBCLASS | TTF_TRANSPARENT,
            hwnd: self.h,
            uId: h as usize,
            lpszText: label.as_mut_ptr(),
            ..Default::default()
        };
        // SAFETY: 子窗口和字符串由同一个页面持有，切页时先释放提示窗口。
        unsafe {
            SendMessageW(
                self.tip,
                TTM_ADDTOOLW,
                0,
                (&desc as *const TTTOOLINFOW) as isize,
            );
        }
        self.tip_text.push(label);
    }
    #[allow(clippy::too_many_arguments)]
    fn control(
        &mut self,
        role: Role,
        id: i32,
        label: &str,
        b: Box4,
        style: u32,
        font: Font,
        tone: isize,
        icon: Icon,
    ) -> HWND {
        let [x, y, w, h] = b.map(|n| px(n, self.dpi));
        let class = match role {
            Role::Label | Role::Center => w!("STATIC"),
            Role::Field => w!("EDIT"),
            _ => w!("BUTTON"),
        };
        let id = if id == 0 {
            1000 + self.children.len() as i32
        } else {
            id
        };
        let s = wide(label);
        // SAFETY: 句柄、子类过程和字体归 UI 线程持有，不将 Rust 对象指针传入消息参数。
        unsafe {
            let item = CreateWindowExW(
                0,
                class,
                s.as_ptr(),
                WS_CHILD | WS_VISIBLE | style,
                x,
                y,
                w,
                h,
                self.h,
                id as isize as HMENU,
                GetModuleHandleW(null()),
                null(),
            );
            if !item.is_null() {
                self.children.push(item);
                self.layer().widgets.insert(
                    item as usize,
                    Widget {
                        role,
                        icon,
                        oblique: matches!(font, Font::Hero | Font::Metric),
                        rect: [x, y, w, h],
                        placeholder: "",
                    },
                );
                SetWindowLongPtrW(item, GWLP_USERDATA, tone);
                SendMessageW(item, WM_SETFONT, self.fonts[font as usize] as usize, 0);
                SetWindowSubclass(item, Some(subclass), 1, 0);
                match tone {
                    PATH | SHELL_ICON | ACTION_ICON | LIST_ICON => self.hint(item, label),
                    ADDRESS => self.hint(item, "选择本机局域网地址"),
                    _ => (),
                }
            }
            item
        }
    }
    pub fn label(&mut self, id: i32, text: &str, b: Box4, font: Font, tone: isize) {
        self.control(
            Role::Label,
            id,
            text,
            b,
            SS_NOPREFIX | SS_LEFT,
            font,
            tone,
            Icon::Blank,
        );
    }
    pub fn centered(&mut self, id: i32, text: &str, b: Box4, font: Font, tone: isize) {
        self.control(
            Role::Center,
            id,
            text,
            b,
            SS_NOPREFIX | SS_CENTER,
            font,
            tone,
            Icon::Blank,
        );
    }
    pub fn button(&mut self, id: i32, text: &str, b: Box4, tone: isize, icon: Icon) {
        let font = match tone {
            MAIN | DANGER => Font::Strong,
            ACTIVE => Font::SmallBold,
            CREAM | MINT => Font::Metric,
            SOFTBUTTON | QUIET | NAV => Font::Small,
            ADDRESS => Font::Latin,
            _ => Font::Text,
        };
        if matches!(tone, MAIN | ACTIVE) {
            let s = &mut self.layer().surface;
            let main = tone == MAIN;
            s.shadow(
                b.map(|v| v as f32),
                if main && b[2] > 215 {
                    17.
                } else {
                    b[3] as f32 / 2.
                },
                if main { 4. } else { 2. },
                if main { 10. } else { 6. },
                s.p.shadow,
                if main { 0.115 } else { 0.085 },
            );
        }
        self.control(
            Role::Button,
            id,
            text,
            b,
            WS_TABSTOP | BS_PUSHBUTTON as u32,
            font,
            tone,
            icon,
        );
    }
    pub fn check(&mut self, id: i32, text: &str, b: Box4, on: bool, icon: Icon) {
        let h = self.control(
            Role::Toggle,
            id,
            text,
            b,
            WS_TABSTOP | BS_AUTOCHECKBOX as u32,
            Font::Text,
            BODY,
            icon,
        );
        unsafe {
            SendMessageW(h, BM_SETCHECK, on as usize, 0);
        }
    }
    pub fn edit(
        &mut self,
        id: i32,
        value: &str,
        b: Box4,
        limit: usize,
        numeric: bool,
        placeholder: &'static str,
    ) {
        self.input(id, value, b, limit, numeric, placeholder, 0);
    }
    #[allow(clippy::too_many_arguments)]
    fn input(
        &mut self,
        id: i32,
        value: &str,
        b: Box4,
        limit: usize,
        numeric: bool,
        placeholder: &'static str,
        end: i32,
    ) {
        let [x, y, w, h] = b;
        let style = WS_TABSTOP | ES_AUTOHSCROLL as u32 | if numeric { ES_NUMBER as u32 } else { 0 };
        let item = self.control(
            Role::Field,
            id,
            value,
            [x + 13, y + (h - 22) / 2, w - 26 - end, 22],
            style,
            Font::Latin,
            EDIT,
            Icon::Blank,
        );
        let layout = self.layer();
        layout.fields.push((item as usize, b));
        if let Some(widget) = layout.widgets.get_mut(&(item as usize)) {
            widget.placeholder = placeholder;
        }
        unsafe {
            SendMessageW(item, EM_SETLIMITTEXT, limit, 0);
            SendMessageW(item, EM_SETMARGINS, 3, 0);
        }
    }
    pub fn combo(&mut self, id: i32, value: &str, b: Box4, items: &[String], editable: bool) {
        self.selector = id;
        if editable {
            let [x, y, w, h] = b;
            self.input(id, value, b, 15, false, "输入或选择 IP", 30);
            self.button(
                PICK,
                "选择发现的电脑",
                [x + w - 37, y + 4, 32, h - 8],
                LIST_ICON,
                Icon::Down,
            );
        } else {
            self.button(id, value, b, ADDRESS, Icon::Down);
        }
        self.choices(id, value, items, editable);
    }
    pub fn choices(&self, id: i32, value: &str, items: &[String], editable: bool) {
        if self.selector != id || !self.has(id) {
            return;
        }
        *self.items.borrow_mut() = items.to_vec();
        self.set(id, value);
        self.enabled(if editable { PICK } else { id }, !items.is_empty());
    }
    fn choose_ip(&self) {
        let items = self.items.borrow();
        if items.is_empty() {
            return;
        }
        // SAFETY: 所有菜单项为程序已校验的 IPv4 字符串。菜单返回序号，仅写入当前页输入框。
        unsafe {
            let menu = CreatePopupMenu();
            if menu.is_null() {
                return;
            }
            let current = self.get(self.selector);
            for (i, item) in items.iter().enumerate() {
                let state = if *item == current {
                    MF_CHECKED
                } else {
                    MF_UNCHECKED
                };
                AppendMenuW(menu, MF_STRING | state, i + 1, wide(item).as_ptr());
            }
            let mut r = RECT::default();
            GetWindowRect(self.handle(self.selector), &mut r);
            let index = TrackPopupMenu(
                menu,
                TPM_LEFTALIGN | TPM_RETURNCMD | TPM_NONOTIFY,
                r.left,
                r.bottom + px(7, self.dpi),
                0,
                self.h,
                null(),
            );
            DestroyMenu(menu);
            if index > 0
                && let Some(ip) = items.get(index as usize - 1)
            {
                self.set(self.selector, ip);
                self.focus(self.selector);
            }
        }
    }
    fn handle(&self, id: i32) -> HWND {
        unsafe { GetDlgItem(self.h, id) }
    }
    pub fn has(&self, id: i32) -> bool {
        !self.handle(id).is_null()
    }
    pub fn get(&self, id: i32) -> String {
        read_text(self.handle(id))
    }
    pub fn checked(&self, id: i32) -> bool {
        unsafe { SendMessageW(self.handle(id), BM_GETCHECK, 0, 0) == BST_CHECKED as isize }
    }
    pub fn enabled(&self, id: i32, on: bool) {
        let h = self.handle(id);
        if !h.is_null() {
            unsafe {
                EnableWindow(h, on as i32);
            }
        }
    }
    pub fn focus(&self, id: i32) {
        let h = self.handle(id);
        if !h.is_null() {
            unsafe {
                SetFocus(h);
            }
        }
    }
    pub fn set(&self, id: i32, text: &str) {
        let h = self.handle(id);
        if !h.is_null() && read_text(h) != text {
            unsafe {
                SetWindowTextW(h, wide(text).as_ptr());
            }
        }
    }
    pub fn tone(&self, id: i32, tone: isize) {
        let h = self.handle(id);
        if !h.is_null() {
            unsafe {
                if GetWindowLongPtrW(h, GWLP_USERDATA) != tone {
                    SetWindowLongPtrW(h, GWLP_USERDATA, tone);
                    InvalidateRect(h, null(), 0);
                }
            }
        }
    }
    pub fn next(&self) -> i32 {
        // SAFETY: 消息仅在拥有窗口的线程分发；不向回调传递 Rust 对象的引用。
        unsafe {
            let mut msg = MSG::default();
            loop {
                if GetMessageW(&mut msg, null_mut(), 0, 0) <= 0 {
                    return CLOSE;
                }
                if msg.hwnd == self.h {
                    if msg.message == ACTION {
                        let id = msg.wParam as i32;
                        if self.selector != 0
                            && (id == PICK || id == self.selector && !self.has(PICK))
                        {
                            self.choose_ip();
                            continue;
                        }
                        return id;
                    }
                    if msg.message == WM_TIMER {
                        return TICK;
                    }
                }
                if self.selector != 0
                    && msg.hwnd == self.handle(self.selector)
                    && ((msg.message == WM_SYSKEYDOWN && msg.wParam == VK_DOWN as usize)
                        || (msg.message == WM_KEYDOWN && msg.wParam == VK_F4 as usize))
                {
                    self.choose_ip();
                    continue;
                }
                if msg.message == WM_KEYDOWN && msg.wParam == VK_ESCAPE as usize && self.has(BACK) {
                    return BACK;
                }
                if IsDialogMessageW(self.h, &msg) == 0 {
                    TranslateMessage(&msg);
                    DispatchMessageW(&msg);
                }
            }
        }
    }
    /// 仅在用户按下复制按钮后写入程序内置的固定文本，不读取剪贴板。
    pub fn copy_text(&self, text: &'static str) -> bool {
        use windows_sys::Win32::System::{DataExchange::*, Memory::*, Ole::CF_UNICODETEXT};
        let source = wide(text);
        // SAFETY: 先准备含终止符的可移动内存。仅当 SetClipboardData 成功后将所有权交给系统。
        unsafe {
            let memory = GlobalAlloc(GMEM_MOVEABLE, std::mem::size_of_val(source.as_slice()));
            if memory.is_null() {
                return false;
            }
            let ptr = GlobalLock(memory).cast::<u16>();
            if ptr.is_null() {
                GlobalFree(memory);
                return false;
            }
            std::ptr::copy_nonoverlapping(source.as_ptr(), ptr, source.len());
            GlobalUnlock(memory);
            if OpenClipboard(self.h) == 0 {
                GlobalFree(memory);
                return false;
            }
            let sent = EmptyClipboard() != 0
                && !SetClipboardData(u32::from(CF_UNICODETEXT), memory).is_null();
            CloseClipboard();
            if !sent {
                GlobalFree(memory);
            }
            sent
        }
    }
    pub fn information(&self, title: &str, body: &str) {
        // SAFETY: 字符串只在同步对话框打开时借给系统。
        unsafe {
            MessageBoxW(
                self.h,
                wide(body).as_ptr(),
                wide(title).as_ptr(),
                MB_OK | MB_ICONINFORMATION,
            );
        }
    }
    pub fn confirm(&self, title: &str, question: &str) -> bool {
        unsafe {
            MessageBoxW(
                self.h,
                wide(question).as_ptr(),
                wide(title).as_ptr(),
                MB_ICONQUESTION | MB_YESNO | MB_DEFBUTTON2,
            ) == IDYES
        }
    }
    pub fn open_optional(&self) -> bool {
        unsafe {
            ShellExecuteW(
                self.h,
                w!("open"),
                w!("ms-settings:optionalfeatures"),
                null(),
                null(),
                SW_SHOWNORMAL,
            ) as isize
                > 32
        }
    }
    pub fn open_services(&self) -> bool {
        let Ok(dir) = crate::system::system_dir() else {
            return false;
        };
        let path = wide(dir.join("services.msc"));
        unsafe {
            ShellExecuteW(
                self.h,
                w!("open"),
                path.as_ptr(),
                null(),
                null(),
                SW_SHOWNORMAL,
            ) as isize
                > 32
        }
    }
    pub fn open_guide(&self) -> bool {
        self.open_microsoft(false)
    }
    pub fn open_ssh_guide(&self) -> bool {
        self.open_microsoft(true)
    }
    fn open_microsoft(&self, account: bool) -> bool {
        let page = if account {
            w!(
                "https://learn.microsoft.com/zh-cn/windows-server/administration/openssh/openssh_keymanagement"
            )
        } else {
            w!(
                "https://learn.microsoft.com/zh-cn/windows-server/administration/openssh/openssh_install_firstuse"
            )
        };
        unsafe {
            ShellExecuteW(self.h, w!("open"), page, null(), null(), SW_SHOWNORMAL) as isize > 32
        }
    }
    pub fn folder(&self) -> Option<PathBuf> {
        if !self.com {
            return None;
        }
        let mut title = [0u16; 260];
        let mut path = [0u16; 260];
        let info = BROWSEINFOW {
            hwndOwner: self.h,
            pszDisplayName: title.as_mut_ptr(),
            lpszTitle: w!("请选择要共享的专用文件夹"),
            ulFlags: BIF_NEWDIALOGSTYLE | BIF_RETURNONLYFSDIRS | BIF_EDITBOX,
            ..Default::default()
        };
        // SAFETY: Shell 返回的 PIDL 由 CoTaskMemFree 释放，路径缓冲区各有 MAX_PATH 个字符。
        unsafe {
            let pidl = SHBrowseForFolderW(&info);
            if pidl.is_null() {
                return None;
            }
            let ok = SHGetPathFromIDListW(pidl, path.as_mut_ptr());
            CoTaskMemFree(pidl.cast());
            if ok == 0 {
                return None;
            }
        }
        let n = path.iter().position(|v| *v == 0)?;
        let selected = PathBuf::from(OsString::from_wide(&path[..n]));
        if !selected.is_absolute() {
            return None;
        }
        Some(selected)
    }
}
impl Drop for Window {
    fn drop(&mut self) {
        unsafe {
            KillTimer(self.h, 1);
            if !self.tip.is_null() {
                DestroyWindow(self.tip);
            }
            DestroyWindow(self.h);
            PAGE.with(|p| p.borrow_mut().take());
            for font in self.fonts.drain(..) {
                DeleteObject(font);
            }
            if self.com {
                CoUninitialize();
            }
        }
    }
}
pub fn error(text: &str) {
    unsafe {
        MessageBoxW(
            null_mut(),
            wide(text).as_ptr(),
            w!("远控MCP"),
            MB_OK | MB_ICONERROR,
        );
    }
}
