//! 短暂的窗口控件指示环。仅视觉提示，不接收输入，不改变焦点。
use super::*;
use windows_sys::Win32::Foundation::{POINT, SIZE};
use windows_sys::core::w;

const N: i32 = 34;
const HIDDEN: &str = "请让选定窗口保持在前台，并确认目标控件没有被遮挡。";
const ERROR: &str = "无法显示控件指示。";
fn pixel(x: i32, y: i32) -> u32 {
    let r = (2 * x + 1 - N).pow(2) + (2 * y + 1 - N).pow(2);
    match r {
        480..=579 | 870..=1024 => 0xffff_ffff,
        580..=869 => 0xff06_7960,
        _ => 0,
    }
}
struct Ring(HWND);
impl Drop for Ring {
    fn drop(&mut self) {
        // SAFETY: 只销毁本线程创建的非交互标记。
        unsafe {
            DestroyWindow(self.0);
        }
    }
}
impl Ring {
    fn show(&self) -> Result<(), String> {
        // SAFETY: 普通层级、鼠标穿透且不激活，切离原窗口或撤销后移除。
        unsafe {
            if SetWindowPos(
                self.0,
                HWND_TOP,
                0,
                0,
                0,
                0,
                SWP_NOACTIVATE | SWP_NOMOVE | SWP_NOSIZE | SWP_SHOWWINDOW,
            ) == 0
                || IsWindowVisible(self.0) == 0
            {
                return Err(ERROR.into());
            }
        }
        Ok(())
    }
    fn make(center: POINT) -> Result<Self, String> {
        let origin = POINT {
            x: center.x.checked_sub(N / 2).ok_or(ERROR)?,
            y: center.y.checked_sub(N / 2).ok_or(ERROR)?,
        };
        // SAFETY: 所有句柄都由当前线程创建并释放。固定尺寸的自绘位图只含双色空心环。
        unsafe {
            let h = CreateWindowExW(
                WS_EX_NOACTIVATE | WS_EX_TRANSPARENT | WS_EX_TOOLWINDOW | WS_EX_LAYERED,
                w!("STATIC"),
                null(),
                WS_POPUP,
                origin.x,
                origin.y,
                N,
                N,
                null_mut(),
                null_mut(),
                null_mut(),
                null(),
            );
            if h.is_null() {
                return Err(ERROR.into());
            }
            let ring = Self(h);
            let dc = CreateCompatibleDC(null_mut());
            if dc.is_null() {
                return Err(ERROR.into());
            }
            let mut spec = BITMAPINFO::default();
            spec.bmiHeader.biSize = size_of::<BITMAPINFOHEADER>() as u32;
            spec.bmiHeader.biWidth = N;
            spec.bmiHeader.biHeight = -N;
            spec.bmiHeader.biPlanes = 1;
            spec.bmiHeader.biBitCount = 32;
            let mut ptr = null_mut();
            let bmp = CreateDIBSection(dc, &spec, DIB_RGB_COLORS, &mut ptr, null_mut(), 0);
            if bmp.is_null() || ptr.is_null() {
                if !bmp.is_null() {
                    DeleteObject(bmp);
                }
                DeleteDC(dc);
                return Err(ERROR.into());
            }
            for y in 0..N {
                for x in 0..N {
                    *ptr.cast::<u32>().add((y * N + x) as usize) = pixel(x, y);
                }
            }
            let old = SelectObject(dc, bmp);
            let blend = BLENDFUNCTION {
                BlendOp: AC_SRC_OVER as u8,
                BlendFlags: 0,
                SourceConstantAlpha: 255,
                AlphaFormat: AC_SRC_ALPHA as u8,
            };
            let ok = !old.is_null()
                && UpdateLayeredWindow(
                    h,
                    null_mut(),
                    &origin,
                    &SIZE { cx: N, cy: N },
                    dc,
                    &POINT::default(),
                    0,
                    &blend,
                    ULW_ALPHA,
                ) != 0;
            if !old.is_null() {
                SelectObject(dc, old);
            }
            DeleteObject(bmp);
            DeleteDC(dc);
            if !ok {
                return Err(ERROR.into());
            }
            Ok(ring)
        }
    }
}
fn center_of(rect: RECT, bounds: [i32; 4]) -> Result<POINT, String> {
    let [x, y, w, h] = bounds;
    if w < 1 || h < 1 {
        return Err(HIDDEN.into());
    }
    let to = POINT {
        x: rect
            .left
            .checked_add(x)
            .and_then(|v| v.checked_add(w / 2))
            .ok_or(HIDDEN)?,
        y: rect
            .top
            .checked_add(y)
            .and_then(|v| v.checked_add(h / 2))
            .ok_or(HIDDEN)?,
    };
    if to.x < rect.left || to.x >= rect.right || to.y < rect.top || to.y >= rect.bottom {
        return Err(HIDDEN.into());
    }
    Ok(to)
}
#[cfg(test)]
#[test]
fn target_center_must_be_inside_the_original_window() {
    let r = RECT {
        left: -500,
        top: 60,
        right: -20,
        bottom: 480,
    };
    let p = center_of(r, [100, 25, 54, 24]).unwrap();
    assert_eq!((p.x, p.y), (-373, 97));
    for bounds in [
        [-100, 5, 40, 10],
        [10, 520, 12, 5],
        [2, 3, 0, 1],
        [i32::MAX, 2, i32::MAX, 4],
        [5, i32::MAX, 1, 1],
    ] {
        assert!(center_of(r, bounds).is_err());
    }
}
/// 只在指针已在原窗口客户区且无鼠标键按下时，移动到由 UIA 复查的控件中心。
/// 不接收屏幕坐标，不产生按下、释放、点击或拖放。
pub(super) fn move_to_control(
    target: &Target,
    rect: RECT,
    bounds: [i32; 4],
    stop: &dyn Fn() -> bool,
) -> Result<bool, String> {
    use windows_sys::Win32::UI::Input::KeyboardAndMouse::{
        GetAsyncKeyState, VK_LBUTTON, VK_MBUTTON, VK_RBUTTON, VK_XBUTTON1, VK_XBUTTON2,
    };
    let hwnd = target.hwnd as HWND;
    let to = center_of(rect, bounds)?;
    target.validate()?;
    let client = interaction::client(target).ok_or(HIDDEN)?;
    let visible = |p: POINT| {
        p.x >= client.left
            && p.y >= client.top
            && p.x < client.right
            && p.y < client.bottom
            && unsafe {
                GetForegroundWindow() == hwnd && GetAncestor(WindowFromPoint(p), GA_ROOT) == hwnd
            }
    };
    // SAFETY: 只检查鼠标是否正在使用。当前指针位置只在本机检查，不记录、不传输。
    unsafe {
        let mut from = POINT::default();
        if GetCursorPos(&mut from) == 0 || !visible(from) || !visible(to) {
            return Err("鼠标需已在选定的前台窗口内，目标控件中心须无遮挡。".into());
        }
        if [VK_LBUTTON, VK_RBUTTON, VK_MBUTTON, VK_XBUTTON1, VK_XBUTTON2]
            .into_iter()
            .any(|key| GetAsyncKeyState(i32::from(key)) < 0)
        {
            return Err("本机用户正在使用鼠标，未移动指针。".into());
        }
        let mut now = POINT::default();
        if stop()
            || GetCursorPos(&mut now) == 0
            || from.x != now.x
            || from.y != now.y
            || !visible(to)
            || !target.rect().is_ok_and(|r| {
                r.left == rect.left
                    && r.top == rect.top
                    && r.right == rect.right
                    && r.bottom == rect.bottom
            })
        {
            return Err("窗口或鼠标位置已变化，未移动指针。".into());
        }
        #[cfg(test)]
        {
            Ok(false)
        }
        #[cfg(not(test))]
        {
            if stop()
                || SetCursorPos(to.x, to.y) == 0
                || GetCursorPos(&mut now) == 0
                || now.x != to.x
                || now.y != to.y
                || !visible(to)
            {
                return Err("未能核对指针位置，请勿自动重复。".into());
            }
            Ok(true)
        }
    }
}
pub(super) fn indicate(
    target: &Target,
    rect: RECT,
    bounds: [i32; 4],
    stop: &dyn Fn() -> bool,
) -> Result<(), String> {
    let center = center_of(rect, bounds)?;
    let hwnd = target.hwnd as HWND;
    let visible = || {
        // SAFETY: 仅读取前台和中心位置的窗口归属，其他窗口的内容不参与判断或输出。
        unsafe {
            GetForegroundWindow() == hwnd
                && GetAncestor(WindowFromPoint(center), GA_ROOT) == hwnd
                && target.rect().is_ok_and(|r| {
                    r.left == rect.left
                        && r.top == rect.top
                        && r.right == rect.right
                        && r.bottom == rect.bottom
                })
        }
    };
    if stop() || !visible() {
        return Err(HIDDEN.into());
    }
    let ring = Ring::make(center)?;
    if stop() || !visible() {
        return Err(HIDDEN.into());
    }
    ring.show()?;
    let end = Instant::now() + Duration::from_millis(1450);
    while Instant::now() < end {
        if stop() {
            return Err(CANCEL.into());
        }
        if !visible() || target.validate().is_err() {
            return Err(HIDDEN.into());
        }
        thread::sleep(Duration::from_millis(40))
    }
    Ok(())
}
#[cfg(test)]
#[test]
fn marker_is_hollow_and_bounded() {
    assert_eq!(pixel(N / 2, N / 2), 0);
    assert_eq!(pixel(0, 0), 0);
    assert_eq!(pixel(0, N / 2), 0);
    assert_eq!(pixel(1, N / 2), 0xffff_ffff);
    assert_eq!(pixel(3, N / 2), 0xff06_7960);
}

#[cfg(test)]
pub(super) fn offscreen_lifecycle() {
    // 只在自有的离屏测试用例里显示和销毁本程序绘制的标记。
    let ring = Ring::make(POINT {
        x: -28000,
        y: -28000,
    })
    .unwrap();
    let h = ring.0;
    // SAFETY: 本线程独占此测试窗口，仅核对它自己的样式、位置、生命周期。
    unsafe {
        assert_eq!(IsWindowVisible(h), 0);
        ring.show().unwrap();
        assert_ne!(IsWindowVisible(h), 0);
        assert_ne!(GetForegroundWindow(), h);
        let style = GetWindowLongW(h, GWL_EXSTYLE) as u32;
        let flags = WS_EX_NOACTIVATE | WS_EX_TRANSPARENT | WS_EX_TOOLWINDOW | WS_EX_LAYERED;
        assert_eq!(style & flags, flags);
        assert_eq!(style & WS_EX_TOPMOST, 0);
        let mut rect = RECT::default();
        assert_ne!(GetWindowRect(h, &mut rect), 0);
        assert_eq!(rect.right - rect.left, N);
        assert_eq!(rect.bottom - rect.top, N);
        drop(ring);
        assert_eq!(IsWindow(h), 0);
    }
}
