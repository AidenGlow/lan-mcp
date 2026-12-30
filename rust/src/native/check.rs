//! 测试时仅绘制自己持有的隐藏窗口。无屏幕、剪贴板或其他窗口读取。
use super::*;
use std::{fs, io::Write};

#[test]
fn viewport() {
    for (native, w, h) in [
        (96, 1024, 720),
        (120, 1366, 710),
        (144, 1366, 708),
        (192, 1920, 982),
        (192, 3840, 2064),
    ] {
        let (scale, width, height) = frame(
            native,
            RECT {
                right: w,
                bottom: h,
                ..Default::default()
            },
        );
        assert!(scale <= native && width <= w && height <= h);
        if h == 2064 {
            assert_eq!(scale, native);
        }
    }
}

impl Window {
    pub(crate) fn check_field_margin(&self, id: i32) {
        let hwnd = self.handle(id);
        let (_, b) = self
            .layout
            .fields
            .iter()
            .find(|(k, _)| *k == hwnd as usize)
            .unwrap();
        let x = px(b[0] + 3, self.dpi);
        let y = px(b[1] + b[3] / 2, self.dpi);
        assert_eq!(input_at(x, y), Some(hwnd));
        unsafe {
            SendMessageW(self.h, WM_LBUTTONDOWN, 0, (x | (y << 16)) as isize);
        }
        self.check_focus(id);
    }
    pub(crate) fn check_focus(&self, id: i32) {
        unsafe {
            assert_eq!(GetFocus(), self.handle(id));
        }
    }
    pub(crate) fn test_dpi(&self, dpi: u32) {
        assert!((88..=240).contains(&dpi));
        unsafe {
            assert_eq!(IsWindowVisible(self.h), 0);
            SetWindowLongPtrW(self.h, GWLP_USERDATA, dpi as isize);
            assert_ne!(
                SetWindowPos(
                    self.h,
                    null_mut(),
                    0,
                    0,
                    px(WIDTH, dpi),
                    px(HEIGHT, dpi),
                    SWP_NOACTIVATE | SWP_NOZORDER | SWP_NOMOVE
                ),
                0
            );
        }
    }
    pub(crate) fn click_for_test(&self, id: i32) {
        unsafe {
            let h = self.handle(id);
            assert!(!h.is_null() && IsWindowEnabled(h) != 0);
            SendMessageW(h, BM_CLICK, 0, 0);
            let mut message = MSG::default();
            loop {
                assert_ne!(
                    PeekMessageW(&mut message, self.h, ACTION, ACTION, PM_REMOVE),
                    0
                );
                if !matches!(message.wParam as i32, ACTIVATED | DPI_CHANGE) {
                    break;
                }
            }
            assert_eq!(message.wParam, id as usize);
        }
    }
    pub(crate) fn enabled_for_test(&self, id: i32) -> bool {
        // SAFETY: 只查询本窗口控件。
        unsafe { IsWindowEnabled(self.handle(id)) != 0 }
    }
    pub(crate) fn mark_check(&self, id: i32, v: bool) {
        unsafe {
            SendMessageW(self.handle(id), BM_SETCHECK, v as usize, 0);
        }
    }
    pub(crate) fn check_view(&self, label: &str) {
        // SAFETY: 在单线程中把 WM_PRINT 请求发送给自有子控件，使用有界 DIB 画布，完成后释放所有 GDI 对象。
        unsafe {
            let mut client = RECT::default();
            assert!(!self.tip.is_null());
            assert_eq!(
                SendMessageW(self.tip, TTM_GETTOOLCOUNT, 0, 0) as usize,
                self.tip_text.len()
            );
            assert_ne!(GetClientRect(self.h, &mut client), 0);
            let (width, height) = (client.right, client.bottom);
            assert_eq!((width, height), (px(WIDTH, self.dpi), px(HEIGHT, self.dpi)));
            assert!(width > 0 && height > 0 && width <= 5000 && height <= 5000);
            let source = GetDC(self.h);
            let dc = CreateCompatibleDC(source);
            let mut bits = null_mut();
            let layout = BITMAPINFOHEADER {
                biSize: size_of::<BITMAPINFOHEADER>() as u32,
                biWidth: width,
                biHeight: height,
                biPlanes: 1,
                biBitCount: 32,
                biCompression: BI_RGB,
                ..Default::default()
            };
            let info = BITMAPINFO {
                bmiHeader: layout,
                ..Default::default()
            };
            let image = CreateDIBSection(source, &info, DIB_RGB_COLORS, &mut bits, null_mut(), 0);
            assert!(!image.is_null() && !bits.is_null());
            let old = SelectObject(dc, image);
            SendMessageW(self.h, WM_PRINTCLIENT, dc as usize, PRF_CLIENT as isize);
            let mut occupied: Vec<(i32, i32, i32, i32, String)> = Vec::new();
            for &child in &self.children {
                assert_eq!(
                    GetDlgItem(self.h, GetDlgCtrlID(child)),
                    child,
                    "{label} 控件编号重复"
                );
                let mut rect = RECT::default();
                assert_ne!(GetWindowRect(child, &mut rect), 0);
                let mut point = POINT {
                    x: rect.left,
                    y: rect.top,
                };
                ScreenToClient(self.h, &mut point);
                let saved = SaveDC(dc);
                SetViewportOrgEx(dc, point.x, point.y, null_mut());
                let w = rect.right - rect.left;
                let h = rect.bottom - rect.top;
                assert!(
                    point.x >= 0
                        && point.y >= 0
                        && point.x + w <= width + 1
                        && point.y + h <= height + 1,
                    "{label} 越界 {}",
                    read_text(child)
                );
                IntersectClipRect(dc, 0, 0, w, h);
                SendMessageW(
                    child,
                    WM_PRINT,
                    dc as usize,
                    (PRF_CLIENT | PRF_CHILDREN | PRF_NONCLIENT | PRF_ERASEBKGND) as isize,
                );
                let class = {
                    let mut buf = [0u16; 64];
                    let n = GetClassNameW(child, buf.as_mut_ptr(), 64);
                    String::from_utf16_lossy(&buf[..n as usize]).to_ascii_lowercase()
                };
                let text = read_text(child);
                let widget = &self.layout.widgets[&(child as usize)];
                let tone = GetWindowLongPtrW(child, GWLP_USERDATA);
                for (x, y, right, bottom, title) in &occupied {
                    assert!(
                        point.x + w <= x + 1
                            || point.y + h <= y + 1
                            || point.x >= right - 1
                            || point.y >= bottom - 1,
                        "{label} 控件重叠 {text:?} 和 {title:?}"
                    );
                }
                occupied.push((point.x, point.y, point.x + w, point.y + h, text.clone()));
                if matches!(tone, ACTION_ICON | SHELL_ICON | LIST_ICON) {
                    assert!(
                        widget.icon != Icon::Blank
                            && !text.is_empty()
                            && w >= px(24, self.dpi)
                            && h >= px(24, self.dpi),
                        "{label} 缺失图标、辅助名称或点击空间 {text}"
                    );
                } else if matches!(tone, CREAM | MINT) {
                    let (title, caption) = text.split_once('\n').expect("双行状态卡");
                    let first = SendMessageW(child, WM_GETFONT, 0, 0) as HFONT;
                    for (line, font, inset, limit) in [
                        (
                            title,
                            first,
                            if widget.role == Role::Button { 52 } else { 30 },
                            31,
                        ),
                        (caption, self.layout.caption_font, 27, 25),
                    ] {
                        SelectObject(dc, font);
                        let mut r = RECT::default();
                        DrawTextW(
                            dc,
                            wide(line).as_ptr(),
                            -1,
                            &mut r,
                            DT_SINGLELINE | DT_CALCRECT | DT_NOPREFIX,
                        );
                        assert!(
                            r.right <= w - px(inset, self.dpi) + 1
                                && r.bottom <= px(limit, self.dpi) + 1,
                            "{label} 状态卡超出范围 {line} 需要 {}×{} 可用 {}×{}",
                            r.right,
                            r.bottom,
                            w - px(inset, self.dpi),
                            px(limit, self.dpi)
                        );
                    }
                } else if tone == TRACK {
                    let value = text.strip_suffix('%').unwrap().parse::<u32>().unwrap();
                    assert!(value <= 100 && h >= px(4, self.dpi) && w > h);
                } else if tone == DIGITS {
                    assert!(text.len() == 4 && w >= px(280, self.dpi) && h >= px(76, self.dpi));
                } else if tone == PATH {
                    assert!(w >= px(250, self.dpi) && !text.is_empty());
                } else if (class == "static" || class == "button") && !text.is_empty() {
                    let inset = match (widget.role, tone) {
                        (Role::Toggle, _) => 87,
                        (Role::Button, ADDRESS) => 34,
                        (Role::Button, _) if widget.icon != Icon::Blank => 25,
                        (_, ERROR | COUNTDOWN) => 23,
                        _ => 0,
                    };
                    let available = w - px(inset, self.dpi);
                    let mut bounds = RECT {
                        right: available,
                        bottom: h,
                        ..Default::default()
                    };
                    SelectObject(dc, SendMessageW(child, WM_GETFONT, 0, 0) as HGDIOBJ);
                    let flags = if class == "button" {
                        DT_SINGLELINE
                    } else {
                        DT_WORDBREAK
                    };
                    DrawTextW(
                        dc,
                        wide(&text).as_ptr(),
                        -1,
                        &mut bounds,
                        DT_CALCRECT | flags | DT_NOPREFIX,
                    );
                    assert!(
                        bounds.bottom <= h + 1 && bounds.right <= available + 1,
                        "{label}: {text} 需要 {}×{} 实际 {available}×{h}",
                        bounds.right,
                        bounds.bottom
                    );
                }
                RestoreDC(dc, saved);
            }
            GdiFlush();
            if let Some(dir) = std::env::var_os("MCP_TEST_SCREENS") {
                let root = PathBuf::from(env!("CARGO_MANIFEST_DIR"))
                    .parent()
                    .unwrap()
                    .join("build/rust/screens");
                assert_eq!(root, PathBuf::from(dir));
                fs::create_dir_all(&root).unwrap();
                let mut file = fs::File::create(root.join(format!("{label}.bmp"))).unwrap();
                let size = (width * height * 4) as u32;
                file.write_all(b"BM").unwrap();
                for item in [
                    size + 54,
                    0,
                    54,
                    40,
                    width as u32,
                    height as u32,
                    (32 << 16) | 1,
                    0,
                    size,
                    0,
                    0,
                    0,
                    0,
                ] {
                    file.write_all(&item.to_le_bytes()).unwrap();
                }
                file.write_all(std::slice::from_raw_parts(bits.cast::<u8>(), size as usize))
                    .unwrap();
            }
            SelectObject(dc, old);
            DeleteObject(image);
            DeleteDC(dc);
            ReleaseDC(self.h, source);
        }
    }
}
