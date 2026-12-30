//! 控件保留 Win32 的键盘、焦点、辅助功能与通知语义。只接管程序内的外观绘制。
use super::*;
use paint::mix;
use std::collections::HashMap;

pub struct Frame {
    pub surface: Surface,
    pub caption_font: HFONT,
    pub widgets: HashMap<usize, Widget>,
    pub fields: Vec<(usize, Box4)>,
}
impl Frame {
    pub fn new(surface: Surface) -> Self {
        Self {
            surface,
            caption_font: null_mut(),
            widgets: HashMap::new(),
            fields: vec![],
        }
    }
}
#[derive(Clone, Copy, Eq, PartialEq)]
pub enum Role {
    Label,
    Center,
    Button,
    Toggle,
    Field,
}
#[derive(Clone, Copy)]
pub struct Widget {
    pub role: Role,
    pub icon: Icon,
    pub oblique: bool,
    pub rect: Box4,
    pub placeholder: &'static str,
}

pub fn color(p: Palette, tone: isize) -> u32 {
    match tone {
        NOTE | STATUS | COUNTDOWN => p.note,
        BODY => p.body,
        GOOD => p.good,
        ERROR | WARNING => p.red,
        ACCENT | DIGITS => p.accent,
        PATH => p.note,
        _ => p.ink,
    }
}
pub(super) fn paint_window(frame: &Frame, dc: HDC) {
    let s = &frame.surface;
    s.blit(dc);
    // 原生输入框只占文字区域，在周围的层上画焦点环，保留输入法、光标和选择。
    for &(key, rect) in &frame.fields {
        let h = key as HWND;
        let [x, y, w, hgt] = rect.map(|v| px(v, s.dpi));
        let mut tile = s.cut(x, y, w, hgt);
        let (tw, th) = tile.size();
        let p = s.p;
        unsafe {
            let focus = GetFocus() == h;
            let enabled = IsWindowEnabled(h) != 0;
            let r = [0., 0., tw, th];
            tile.fill(r, 12., if enabled { p.field } else { p.disabled }, 1.);
            tile.stroke(
                r,
                12.,
                if focus { 2. } else { 1. },
                if focus { p.focus } else { p.line },
                if enabled { 1. } else { 0.5 },
            );
            let saved = SaveDC(dc);
            OffsetViewportOrgEx(dc, x, y, null_mut());
            tile.blit(dc);
            RestoreDC(dc, saved);
        }
    }
}

struct ButtonState {
    off: bool,
    down: bool,
    checked: bool,
    hot: bool,
    focus: bool,
}
impl ButtonState {
    fn current(h: HWND) -> Self {
        unsafe {
            let flags = SendMessageW(h, BM_GETSTATE, 0, 0) as u32;
            let off = IsWindowEnabled(h) == 0;
            Self {
                off,
                down: flags & BST_PUSHED != 0,
                checked: flags & BST_CHECKED != 0,
                hot: !off && HOVER.get() == h as usize,
                focus: !off
                    && GetFocus() == h
                    && SendMessageW(h, WM_QUERYUISTATE, 0, 0) as u32 & UISF_HIDEFOCUS == 0,
            }
        }
    }
    fn background(&self, s: &mut Surface, tone: isize) -> u32 {
        let p = s.p;
        let (w, h) = s.size();
        let rect = [0., 0., w, h];
        let r = match tone {
            MAIN if w > 215. => 17.,
            CREAM | MINT => 20.,
            DANGER => 15.,
            _ => h * 0.5,
        };
        let mut fg = match tone {
            MAIN | ACTIVE if !self.off => {
                let base = p.pick(0x072f26, 0xb7ecd0);
                let fill = if self.down {
                    p.pick(0x021e18, 0x7eb99e)
                } else if self.hot {
                    p.pick(0x145143, 0xd5fae4)
                } else {
                    base
                };
                s.fill(rect, r, fill, 1.);
                p.pick(0xf8fff9, 0x062b20)
            }
            MAIN | ACTIVE => {
                s.fill(rect, r, p.pick(0xc6d5ce, 0x345348), 1.);
                p.note
            }
            CREAM | MINT => {
                let fill = if tone == CREAM {
                    p.pick(0xfffaee, 0x433d2d)
                } else {
                    p.pick(0xeffef6, 0x244b3e)
                };
                let edge = if tone == CREAM {
                    p.pick(0x764929, 0xffdea6)
                } else {
                    p.pick(0x0e4936, 0xb7f2d7)
                };
                s.fill(rect, r, fill, 0.99);
                if self.hot || self.down {
                    s.fill(rect, r, edge, if self.down { 0.115 } else { 0.047 });
                    s.stroke(rect, r, 1., edge, 0.42);
                }
                edge
            }
            SOFTBUTTON | DANGER => {
                let ink = if tone == DANGER { p.red } else { p.accent };
                if self.hot || self.down {
                    s.fill(rect, r, ink, if self.down { 0.095 } else { 0.052 });
                }
                s.stroke(
                    rect,
                    r,
                    1.15,
                    ink,
                    if self.off {
                        0.24
                    } else if self.hot {
                        1.
                    } else {
                        0.68
                    },
                );
                ink
            }
            NAV | SHELL_ICON | QUIET | ADDRESS | ACTION_ICON | LIST_ICON => {
                if tone == LIST_ICON {
                    s.fill(rect, 0., p.field, 1.);
                }
                if self.hot || self.down {
                    s.fill(rect, r, p.accent, if self.down { 0.16 } else { 0.075 });
                }
                if tone == QUIET || self.hot {
                    p.accent
                } else if tone == ADDRESS {
                    p.ink
                } else {
                    p.note
                }
            }
            _ => p.body,
        };
        if self.off {
            fg = p.subtle;
        }
        if self.focus {
            if matches!(tone, MAIN | ACTIVE) {
                s.stroke([3., 3., w - 6., h - 6.], r - 3., 1.8, fg, 1.);
            } else {
                s.stroke(rect, r, 2., p.focus, 1.);
            }
        }
        fg
    }
    fn toggle(&self, s: &mut Surface, icon: Icon) -> u32 {
        let (w, h) = s.size();
        let p = s.p;
        if self.hot || self.down {
            s.fill(
                [0., 0., w, h],
                11.,
                p.accent,
                if self.down { 0.11 } else { 0.045 },
            );
        }
        if self.focus {
            s.stroke([0., 0., w, h], 11., 2., p.focus, 1.);
        }
        let fg = if self.off { p.subtle } else { p.body };
        s.icon(
            icon,
            16.,
            h / 2.,
            19.5,
            if self.off { p.subtle } else { p.note },
        );
        let x = w - 44.;
        let y = h / 2. - 10.5;
        let c = if self.off {
            p.pick(0xdbe4df, 0x344f45)
        } else if self.checked {
            p.pick(0x0d4436, 0x94d9b7)
        } else {
            p.pick(0x81998e, 0x577669)
        };
        let rail = if self.down { mix(c, p.ink, 0.15) } else { c };
        s.fill([x, y, 37., 21.], 10.5, rail, 1.);
        let cx = if self.checked { x + 26.5 } else { x + 10.5 };
        s.dot(cx, h / 2. + 0.68, 8.6, 0x142a24, 0.17);
        s.dot(
            cx,
            h / 2.,
            8.0,
            if p.dark && self.checked {
                p.block
            } else {
                0xffffff
            },
            if self.off { 0.8 } else { 1. },
        );
        fg
    }
}
fn extent(dc: HDC, text: &[u16]) -> i32 {
    let mut area = RECT::default();
    unsafe {
        DrawTextW(
            dc,
            text.as_ptr(),
            -1,
            &mut area,
            DT_NOPREFIX | DT_SINGLELINE | DT_CALCRECT,
        );
    }
    area.right
}

fn digits(s: &mut Surface, dc: HDC, text: &str) {
    let (w, h) = s.size();
    let p = s.p;
    let gap = 13.;
    let size = 60.;
    let left = (w - size * 4. - gap * 3.) / 2.;
    let top = (h - 75.) / 2.;
    let slot = |i: usize| [left + i as f32 * (size + gap), top, size, 75.];
    for i in 0..4 {
        let rect = slot(i);
        s.shadow(rect, 16., 4., 8., p.shadow, 0.10);
        s.fill(rect, 16., p.field, 0.94);
        s.stroke(rect, 16., 1., p.line, 0.82);
    }
    s.blit(dc);
    unsafe {
        SetTextColor(dc, gdi(p.ink));
        for (i, digit) in text.chars().take(4).enumerate() {
            let [x, y, ww, hh] = slot(i).map(|v| (v * s.unit()).round() as i32);
            let mut r = RECT {
                left: x,
                top: y - px(2, s.dpi),
                right: x + ww,
                bottom: y + hh - px(2, s.dpi),
            };
            DrawTextW(
                dc,
                wide(digit.to_string()).as_ptr(),
                -1,
                &mut r,
                DT_CENTER | DT_SINGLELINE | DT_VCENTER | DT_NOPREFIX,
            );
        }
    }
}
fn metric_caption(p: Palette, tone: isize) -> u32 {
    if tone == CREAM {
        p.pick(0x795937, 0xdec8a3)
    } else {
        p.pick(0x436451, 0xaddbc5)
    }
}
// 主值和小标题共用完整的点击区域，保持原生按钮与键盘行为。
fn metric(
    frame: &Frame,
    item: &Widget,
    h: HWND,
    dc: HDC,
    s: &mut Surface,
    tone: isize,
    text: &str,
) {
    let (value, caption) = text.split_once('\n').unwrap_or((text, ""));
    let active = item.role == Role::Button;
    let state = if active {
        ButtonState::current(h)
    } else {
        ButtonState {
            off: false,
            down: false,
            checked: false,
            hot: false,
            focus: false,
        }
    };
    let fg = state.background(s, tone);
    let dpi = s.dpi;
    let w = s.w;
    let height = s.h;
    let left = px(18, dpi);
    let mut main = RECT {
        left,
        top: px(8, dpi),
        right: w - px(if active { 34 } else { 12 }, dpi),
        bottom: px(39, dpi),
    };
    let mut detail = RECT {
        left,
        top: px(37, dpi),
        right: w - px(9, dpi),
        bottom: height - px(8, dpi),
    };
    let flags = DT_SINGLELINE | DT_VCENTER | DT_NOPREFIX;
    if active {
        s.icon(Icon::Right, s.size().0 - 19., 24., 16., fg);
    }
    let caption_color = metric_caption(s.p, tone);
    // SAFETY: 该 DC 与两个字体在本次控件绘制结束前有效。
    unsafe {
        let first = typeface::composite(s, dc, value, main, flags, fg, true);
        let old = SelectObject(dc, frame.caption_font);
        let second = typeface::composite(s, dc, caption, detail, flags, caption_color, false);
        s.blit(dc);
        if !second {
            SetTextColor(dc, gdi(caption_color));
            DrawTextW(dc, wide(caption).as_ptr(), -1, &mut detail, flags);
        }
        SelectObject(dc, old);
        if !first {
            SetTextColor(dc, gdi(fg));
            DrawTextW(dc, wide(value).as_ptr(), -1, &mut main, flags);
        }
    }
}
fn render(frame: &Frame, item: &Widget, h: HWND, dc: HDC) {
    let [x, y, w, ht] = item.rect;
    let mut s = frame.surface.cut(x, y, w, ht);
    let (width, height) = s.size();
    let dpi = s.dpi;
    let p = s.p;
    let tone = unsafe { GetWindowLongPtrW(h, GWLP_USERDATA) };
    let mut text = read_text(h);
    let mut fg = color(p, tone);
    let mut area = RECT {
        right: w,
        bottom: ht,
        ..Default::default()
    };
    let mut flags = DT_SINGLELINE | DT_VCENTER | DT_NOPREFIX;
    let mut hide = false;
    unsafe {
        let f = SendMessageW(h, WM_GETFONT, 0, 0) as HFONT;
        if !f.is_null() {
            SelectObject(dc, f);
        }
        SetBkMode(dc, TRANSPARENT as i32);
    }
    if matches!(tone, CREAM | MINT) {
        metric(frame, item, h, dc, &mut s, tone, &text);
        return;
    }
    match item.role {
        Role::Label | Role::Center => {
            if tone == TRACK {
                let fraction = text
                    .trim_end_matches('%')
                    .parse::<u32>()
                    .unwrap_or_default()
                    .min(100) as f32
                    / 100.;
                s.fill(
                    [0., 0., width, height],
                    height / 2.,
                    p.pick(0xd9f8e8, 0x3b6254),
                    1.,
                );
                if fraction > 0. {
                    s.fill(
                        [0., 0., width * fraction, height],
                        height / 2.,
                        p.pick(0x195342, 0xb7ecd0),
                        1.,
                    );
                }
                s.blit(dc);
                return;
            }
            if tone == DIGITS {
                digits(&mut s, dc, &text);
                return;
            }
            if item.role == Role::Center {
                flags |= DT_CENTER
            }
            if matches!(tone, STATUS | ERROR) {
                flags &= !DT_VCENTER;
                area.top = px(2, dpi);
            }
            if tone == ERROR {
                s.icon(Icon::Alert, 8., 11., 16., p.red);
                area.left = px(23, dpi);
            }
            if tone == COUNTDOWN {
                let ink = extent(dc, &wide(&text));
                let start = ((w - ink - px(22, dpi)) / 2).max(0);
                s.icon(
                    Icon::Timer,
                    start as f32 / s.unit() + 8.,
                    height / 2.,
                    16.,
                    fg,
                );
                area.left = start + px(22, dpi);
                area.right = w - start;
            }
            if tone == PATH {
                flags |= DT_PATH_ELLIPSIS;
            } else if extent(dc, &wide(&text)) > area.right - area.left {
                flags = (flags & DT_CENTER) | DT_NOPREFIX | DT_WORDBREAK;
                let mut needed = area;
                unsafe {
                    DrawTextW(
                        dc,
                        wide(&text).as_ptr(),
                        -1,
                        &mut needed,
                        flags | DT_CALCRECT,
                    );
                }
                area.top = ((ht - needed.bottom) / 2).max(0);
            }
        }
        Role::Field => {
            let enabled = unsafe { IsWindowEnabled(h) != 0 };
            s.pixels.fill(if enabled { p.field } else { p.disabled });
            fg = if enabled { p.ink } else { p.subtle };
            if text.is_empty() {
                fg = if enabled { p.note } else { p.subtle };
                text = item.placeholder.to_owned();
            }
            flags |= DT_END_ELLIPSIS;
        }
        Role::Toggle => {
            let b = ButtonState::current(h);
            fg = b.toggle(&mut s, item.icon);
            area.left = px(35, dpi);
            area.right -= px(52, dpi);
        }
        Role::Button => {
            let b = ButtonState::current(h);
            fg = b.background(&mut s, tone);
            let cy = height / 2.;
            if tone == ADDRESS {
                s.icon(Icon::Down, width - 14., cy, 14., fg);
                area.left = px(10, dpi);
                area.right -= px(24, dpi);
                if text.is_empty() {
                    text = "暂无地址".into();
                }
            } else if matches!(tone, SHELL_ICON | ACTION_ICON | LIST_ICON) {
                hide = true;
                let size = if tone == ACTION_ICON { 17. } else { 18. };
                s.icon(item.icon, width / 2., cy, size, fg);
            } else {
                flags |= DT_CENTER;
                if item.icon != Icon::Blank {
                    let m = extent(dc, &wide(&text)) as f32 / s.unit();
                    let icon_size = if matches!(tone, ACTIVE | NAV | MAIN | DANGER) {
                        17.
                    } else {
                        15.
                    };
                    let gap = if icon_size > 16. { 8. } else { 5. };
                    let shift = icon_size + gap;
                    let after = matches!(item.icon, Icon::Arrow | Icon::Right | Icon::Launch);
                    let dir = if after { 1. } else { -1. };
                    let center = width / 2. + dir * (m + gap) / 2.;
                    s.icon(item.icon, center, cy, icon_size, fg);
                    if after {
                        area.right -= (shift * s.unit()).round() as i32;
                    } else {
                        area.left += (shift * s.unit()).round() as i32;
                    }
                }
            }
        }
    }
    let painted = hide || typeface::composite(&mut s, dc, &text, area, flags, fg, item.oblique);
    s.blit(dc);
    if !painted {
        unsafe {
            SetTextColor(dc, gdi(fg));
            DrawTextW(dc, wide(text).as_ptr(), -1, &mut area, flags);
        }
    }
}
fn display_child(frame: &Frame, item: &Widget, h: HWND, dest: HDC) {
    // SAFETY: 每次绘制使用独立的兼容位图。释放前恢复旧对象，防止选入字体和 GDI 句柄泄漏。
    unsafe {
        let [_, _, w, ht] = item.rect;
        let dc = CreateCompatibleDC(dest);
        if dc.is_null() {
            return;
        }
        let texture = CreateCompatibleBitmap(dest, w, ht);
        if !texture.is_null() {
            let old = SelectObject(dc, texture);
            let saved = SaveDC(dc);
            render(frame, item, h, dc);
            RestoreDC(dc, saved);
            BitBlt(dest, 0, 0, w, ht, dc, 0, 0, SRCCOPY);
            SelectObject(dc, old);
            DeleteObject(texture);
        }
        DeleteDC(dc);
    }
}
pub(super) unsafe extern "system" fn subclass(
    h: HWND,
    msg: u32,
    wp: WPARAM,
    lp: LPARAM,
    _id: usize,
    _data: usize,
) -> LRESULT {
    // SAFETY: 控件销毁时立即解绑。保持原生编辑、按键、辅助技术和焦点处理链。
    unsafe {
        if msg == WM_NCDESTROY {
            RemoveWindowSubclass(h, Some(subclass), 1);
            return DefSubclassProc(h, msg, wp, lp);
        }
        let Some(frame) = visible_frame() else {
            return DefSubclassProc(h, msg, wp, lp);
        };
        let Some(item) = frame.widgets.get(&(h as usize)) else {
            return DefSubclassProc(h, msg, wp, lp);
        };
        let edit = item.role == Role::Field;
        let button = matches!(item.role, Role::Button | Role::Toggle);
        match msg {
            WM_ERASEBKGND if !edit => return 1,
            WM_PAINT | WM_PRINTCLIENT | WM_PRINT => {
                if edit && msg == WM_PAINT && GetFocus() == h {
                    return DefSubclassProc(h, msg, wp, lp);
                }
                let mut ps = PAINTSTRUCT::default();
                let dc = if msg == WM_PAINT {
                    BeginPaint(h, &mut ps)
                } else {
                    wp as HDC
                };
                if !dc.is_null() {
                    display_child(&frame, item, h, dc);
                }
                if msg == WM_PAINT {
                    EndPaint(h, &ps);
                }
                return 0;
            }
            WM_SETCURSOR if button && IsWindowEnabled(h) != 0 => {
                SetCursor(LoadCursorW(null_mut(), IDC_HAND));
                return 1;
            }
            WM_MOUSEMOVE if button && HOVER.get() != h as usize => {
                HOVER.set(h as usize);
                let mut evt = TRACKMOUSEEVENT {
                    cbSize: size_of::<TRACKMOUSEEVENT>() as u32,
                    dwFlags: TME_LEAVE,
                    hwndTrack: h,
                    dwHoverTime: 0,
                };
                TrackMouseEvent(&mut evt);
                InvalidateRect(h, null(), 0);
            }
            WM_MOUSELEAVE if button => {
                if HOVER.get() == h as usize {
                    HOVER.set(0);
                }
                InvalidateRect(h, null(), 0);
            }
            WM_NCHITTEST if matches!(item.role, Role::Label | Role::Center) => {
                return if GetWindowLongPtrW(h, GWLP_USERDATA) == PATH {
                    HTCLIENT as isize
                } else {
                    HTTRANSPARENT as isize
                };
            }
            _ => (),
        }
        let result = DefSubclassProc(h, msg, wp, lp);
        if matches!(
            msg,
            WM_SETTEXT | WM_ENABLE | WM_KILLFOCUS | WM_SETFOCUS | WM_UPDATEUISTATE
        ) || button
            && matches!(
                msg,
                WM_LBUTTONDOWN
                    | WM_LBUTTONUP
                    | BM_SETCHECK
                    | BM_SETSTATE
                    | WM_CAPTURECHANGED
                    | WM_KEYUP
                    | WM_KEYDOWN
            )
        {
            InvalidateRect(h, null(), 0);
            if edit && matches!(msg, WM_ENABLE | WM_SETFOCUS | WM_KILLFOCUS) {
                InvalidateRect(GetParent(h), null(), 0);
            }
        }
        result
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    fn luminance(color: u32) -> f32 {
        let linear = |channel: u32| {
            let f = (channel & 255) as f32 / 255.;
            if f <= 0.04045 {
                f / 12.92
            } else {
                ((f + 0.055) / 1.055).powf(2.4)
            }
        };
        0.2126 * linear(color >> 16) + 0.7152 * linear(color >> 8) + 0.0722 * linear(color)
    }
    fn check_text(fg: u32, bg: u32) {
        let a = luminance(fg) + 0.05;
        let b = luminance(bg) + 0.05;
        let ratio = a.max(b) / a.min(b);
        assert!(
            ratio >= 4.5,
            "文字对比度不足 {fg:06x} / {bg:06x} = {ratio:.2}"
        );
    }
    #[test]
    fn theme_contrast() {
        for dark in [false, true] {
            let mut s = Surface::backdrop(96, dark);
            let p = s.p;
            s.card([267, 199, 395, 218], p.pick(0xfdfefd, 0x233f36), 0.925);
            for (x, y) in [(60, 210), (300, 260), (562, 375), (160, 500), (334, 488)] {
                let pixel = s.pixels[y * s.w as usize + x];
                for fg in [p.ink, p.body, p.note, p.good, p.red, p.accent] {
                    check_text(fg, pixel);
                }
            }
            for x in (70..632).step_by(18) {
                check_text(p.note, s.pixels[142 * s.w as usize + x]);
                check_text(p.note, s.pixels[158 * s.w as usize + x]);
            }
            for (hot, down) in [(false, false), (true, false), (true, true)] {
                let state = ButtonState {
                    off: false,
                    down,
                    checked: false,
                    hot,
                    focus: false,
                };
                for (tone, x, y, w, h) in [
                    (MAIN, 70, 447, 179, 46),
                    (SOFTBUTTON, 521, 315, 121, 34),
                    (SOFTBUTTON, 489, 108, 173, 38),
                    (DANGER, 476, 457, 186, 47),
                    (ADDRESS, 79, 374, 161, 34),
                    (ACTIVE, 254, 23, 106, 36),
                    (NAV, 372, 23, 106, 36),
                    (CREAM, 267, 435, 189, 70),
                    (MINT, 473, 435, 189, 70),
                ] {
                    let mut button = s.cut(x, y, w, h);
                    let fg = state.background(&mut button, tone);
                    for (x, y) in [(18, 10), (w / 2, h / 2), (w - 21, h - 15)] {
                        let bg = button.pixels[(y * w + x) as usize];
                        check_text(fg, bg);
                        if matches!(tone, CREAM | MINT) {
                            check_text(metric_caption(p, tone), bg);
                        }
                    }
                }
            }
        }
    }
}
