//! GDI 在小字号下会把中文粗体过度贴齐像素。以设备分辨率的整数倍栅格化文字，
//! 在写回 32 位画布时按覆盖率混合，避免浅、深主题产生彩边。
use super::*;
use paint::mix;

pub fn composite(
    s: &mut Surface,
    source: HDC,
    text: &str,
    mut bounds: RECT,
    flags: u32,
    fg: u32,
    oblique: bool,
) -> bool {
    if text.is_empty() {
        return true;
    }
    let factor = if s.dpi < 120 { 3 } else { 2 };
    let w = s.w * factor;
    let h = s.h * factor;
    let description = BITMAPINFO {
        bmiHeader: BITMAPINFOHEADER {
            biSize: size_of::<BITMAPINFOHEADER>() as u32,
            biWidth: w,
            biHeight: -h,
            biPlanes: 1,
            biBitCount: 32,
            biCompression: BI_RGB,
            ..Default::default()
        },
        ..Default::default()
    };
    // SAFETY: 蒙版尺寸来自本地控件，DIB 以 u32 对齐。GdiFlush 后读取，销毁前恢复 DC。
    unsafe {
        let dc = CreateCompatibleDC(source);
        if dc.is_null() {
            return false;
        }
        let mut address = null_mut();
        let bitmap = CreateDIBSection(
            source,
            &description,
            DIB_RGB_COLORS,
            &mut address,
            null_mut(),
            0,
        );
        if bitmap.is_null() || address.is_null() {
            if !bitmap.is_null() {
                DeleteObject(bitmap);
            }
            DeleteDC(dc);
            return false;
        }
        let old = SelectObject(dc, bitmap);
        let font = GetCurrentObject(source, OBJ_FONT as u32);
        let old_font = SelectObject(dc, font);
        // 用约 8° 的轻倾角保持中文标题笔画间距，正文和输入框保持直立。
        let tilt = if oblique { 0.14 * factor as f32 } else { 0. };
        let transform = XFORM {
            eM11: factor as f32,
            eM22: factor as f32,
            eM21: -tilt,
            eDx: tilt * (bounds.top + bounds.bottom) as f32 * 0.5,
            ..Default::default()
        };
        PatBlt(dc, 0, 0, w, h, BLACKNESS);
        SetTextColor(dc, 0xffffff);
        SetBkMode(dc, TRANSPARENT as i32);
        let drawn = SetGraphicsMode(dc, GM_ADVANCED) != 0
            && SetWorldTransform(dc, &transform) != 0
            && DrawTextW(dc, wide(text).as_ptr(), -1, &mut bounds, flags) > 0
            && GdiFlush() != 0;
        if drawn {
            let mask = std::slice::from_raw_parts(address.cast::<u32>(), (w * h) as usize);
            composite_mask(s, mask, factor as usize, fg);
        }
        SelectObject(dc, old_font);
        SelectObject(dc, old);
        DeleteObject(bitmap);
        DeleteDC(dc);
        drawn
    }
}
fn composite_mask(s: &mut Surface, mask: &[u32], factor: usize, fg: u32) {
    let stride = s.w as usize * factor;
    let max = (factor * factor * 255) as f32;
    for (out, rows) in s
        .pixels
        .chunks_exact_mut(s.w as usize)
        .zip(mask.chunks_exact(stride * factor))
    {
        for (x, pixel) in out.iter_mut().enumerate() {
            let start = x * factor;
            let mut sum = 0;
            for row in rows.chunks_exact(stride) {
                for &v in &row[start..start + factor] {
                    sum += (v >> 8) & 255;
                }
            }
            if sum != 0 {
                let coverage = sum as f32 / max;
                *pixel = mix(*pixel, fg, coverage * (1.22 - 0.22 * coverage));
            }
        }
    }
}
