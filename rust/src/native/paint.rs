//! 单窗口的离屏绘制。像素为 0x00RRGGBB，只有交给 GDI 画文字时才交换红蓝通道。
use super::{Box4, HEIGHT, WIDTH, px};
use windows_sys::Win32::Graphics::Gdi::*;

#[derive(Clone, Copy)]
pub struct Palette {
    pub dark: bool,
    pub ink: u32,
    pub body: u32,
    pub note: u32,
    pub subtle: u32,
    pub line: u32,
    pub field: u32,
    pub disabled: u32,
    pub accent: u32,
    pub focus: u32,
    pub good: u32,
    pub red: u32,
    pub block: u32,
    pub shadow: u32,
    pub shine: u32,
}
impl Palette {
    pub fn new(dark: bool) -> Self {
        if dark {
            Self {
                dark,
                ink: 0xe8f5ed,
                body: 0xd7ece3,
                note: 0xadcac0,
                subtle: 0x819f95,
                line: 0x485f57,
                field: 0x132b24,
                disabled: 0x27423b,
                accent: 0xc1efdb,
                focus: 0x95e4c3,
                good: 0x9ae5c0,
                red: 0xffb9ae,
                block: 0x152e28,
                shadow: 0x000d09,
                shine: 0xd1ffeb,
            }
        } else {
            Self {
                dark,
                ink: 0x0b3026,
                body: 0x173e33,
                note: 0x3a554c,
                subtle: 0x728a80,
                line: 0xb0c4bb,
                field: 0xffffff,
                disabled: 0xe2ece7,
                accent: 0x064133,
                focus: 0x196e55,
                good: 0x0d583f,
                red: 0x822e22,
                block: 0xf7faf8,
                shadow: 0x0a2b21,
                shine: 0xffffff,
            }
        }
    }
    pub fn pick(self, day: u32, night: u32) -> u32 {
        if self.dark { night } else { day }
    }
}
#[inline]
pub fn mix(a: u32, b: u32, v: f32) -> u32 {
    let w = (v.clamp(0., 1.) * 256. + 0.5) as u32;
    let i = 256 - w;
    let rb = 0xff00ff;
    let g = 0x00ff00;
    ((((a & rb) * i + (b & rb) * w + 0x800080) >> 8) & rb)
        | ((((a & g) * i + (b & g) * w + 0x8000) >> 8) & g)
}
pub fn gdi(rgb: u32) -> u32 {
    (rgb & 0x00ff00) | (rgb >> 16) | ((rgb & 255) << 16)
}

#[derive(Clone)]
pub struct Surface {
    pub w: i32,
    pub h: i32,
    pub dpi: u32,
    pub p: Palette,
    pub pixels: Vec<u32>,
}
impl Surface {
    pub fn backdrop(dpi: u32, dark: bool) -> Self {
        let mut s = Self::new(px(WIDTH, dpi), px(HEIGHT, dpi), dpi, Palette::new(dark));
        s.wallpaper();
        // 所有页面共享不变的磨砂层。仅在窗口初始化、DPI 或主题改变时计算。
        s.glass([60, 17, 612, 48], true);
        s.mark(82., 30., 22.);
        s.glass([34, 83, 664, 452], false);
        s
    }
    pub fn new(w: i32, h: i32, dpi: u32, p: Palette) -> Self {
        Self {
            w,
            h,
            dpi,
            p,
            pixels: vec![p.block; (w * h) as usize],
        }
    }
    pub fn cut(&self, x: i32, y: i32, w: i32, h: i32) -> Self {
        let mut tile = Self::new(w, h, self.dpi, self.p);
        if x < 0 || y < 0 || x + w > self.w || y + h > self.h {
            return tile;
        }
        for r in 0..h {
            let source = ((r + y) * self.w + x) as usize;
            let target = (r * w) as usize;
            tile.pixels[target..target + w as usize]
                .copy_from_slice(&self.pixels[source..source + w as usize]);
        }
        tile
    }
    pub fn blit(&self, dc: HDC) {
        let info = BITMAPINFO {
            bmiHeader: BITMAPINFOHEADER {
                biSize: size_of::<BITMAPINFOHEADER>() as u32,
                biWidth: self.w,
                biHeight: -self.h,
                biPlanes: 1,
                biBitCount: 32,
                biCompression: BI_RGB,
                ..Default::default()
            },
            ..Default::default()
        };
        // SAFETY: 顶向下的 32 位 DIB，每行恰为 w 个 u32。GDI 在返回前完成读取。
        unsafe {
            SetDIBitsToDevice(
                dc,
                0,
                0,
                self.w as u32,
                self.h as u32,
                0,
                0,
                0,
                self.h as u32,
                self.pixels.as_ptr().cast(),
                &info,
                DIB_RGB_COLORS,
            );
        }
    }
    pub fn unit(&self) -> f32 {
        self.dpi as f32 / 96.
    }
    pub fn size(&self) -> (f32, f32) {
        (self.w as f32 / self.unit(), self.h as f32 / self.unit())
    }
    pub fn map(&mut self, rect: [f32; 4], mut f: impl FnMut(f32, f32, u32) -> u32) {
        let [x, y, w, h] = rect;
        let u = self.unit();
        let l = ((x * u) as i32).max(0);
        let t = ((y * u) as i32).max(0);
        let r = (((x + w) * u + 1.) as i32).min(self.w);
        let b = (((y + h) * u + 1.) as i32).min(self.h);
        for iy in t..b {
            let start = iy * self.w;
            let sy = (iy as f32 + 0.5) / u;
            for ix in l..r {
                let pixel = &mut self.pixels[(start + ix) as usize];
                *pixel = f((ix as f32 + 0.5) / u, sy, *pixel);
            }
        }
    }
    // 有符号距离按物理像素做边缘覆盖，按钮和面板在不同缩放下均无锯齿。
    pub fn shape(
        &mut self,
        rect: [f32; 4],
        radius: f32,
        extra: f32,
        mut f: impl FnMut(f32, f32, f32, u32) -> u32,
    ) {
        let [x, y, w, h] = rect;
        let r = radius.min(h * 0.5).min(w * 0.5).max(0.);
        let cx = x + w * 0.5;
        let cy = y + h * 0.5;
        let hw = w * 0.5 - r;
        let hh = h * 0.5 - r;
        let d = extra + 1.5;
        self.map([x - d, y - d, w + d * 2., h + d * 2.], |sx, sy, base| {
            let ax = (sx - cx).abs() - hw;
            let ay = (sy - cy).abs() - hh;
            let dist = if ax > 0. && ay > 0. {
                (ax * ax + ay * ay).sqrt()
            } else {
                ax.max(ay)
            } - r;
            f(dist, (sx - x) / w, (sy - y) / h, base)
        });
    }
    pub fn fill(&mut self, rect: [f32; 4], r: f32, c: u32, a: f32) {
        let u = self.unit();
        self.shape(rect, r, 0., |dist, _, _, base| {
            mix(base, c, (0.5 - dist * u).clamp(0., 1.) * a)
        })
    }
    pub fn stroke(&mut self, rect: [f32; 4], r: f32, weight: f32, c: u32, a: f32) {
        let u = self.unit();
        self.shape(rect, r, 0., |dist, _, _, base| {
            let amount = 0.5 + (weight * 0.5 - (dist + weight * 0.5).abs()) * u;
            mix(base, c, amount.clamp(0., 1.) * a)
        })
    }
    pub fn shadow(
        &mut self,
        mut rect: [f32; 4],
        r: f32,
        offset: f32,
        falloff: f32,
        col: u32,
        alpha: f32,
    ) {
        rect[1] += offset;
        self.shape(rect, r, falloff, |dist, _, _, base| {
            // 仅计算形状边缘，内部留给半透明层透出背景色。
            let a = (1. - dist.max(0.) / falloff).clamp(0., 1.);
            let b = (1. + dist.min(0.) / (falloff * 0.6)).clamp(0., 1.);
            mix(base, col, alpha * a * a * b)
        });
    }
    fn glass(&mut self, rect: Box4, nav: bool) {
        let q = rect.map(|n| n as f32);
        let p = self.p;
        let u = self.unit();
        let r = if nav { q[3] * 0.5 } else { 36. };
        self.shadow(
            q,
            r,
            if nav { 5. } else { 14. },
            if nav { 17. } else { 37. },
            p.shadow,
            if p.dark { 0.25 } else { 0.14 },
        );
        self.shadow(q, r, 1.5, 7., p.shadow, 0.065);
        let tint = if p.dark {
            0.83
        } else if nav {
            0.60
        } else {
            0.685
        };
        self.shape(q, r, 0., |d, x, y, base| {
            let fade = 0.012 * (1. - y) - 0.015 * x;
            let layer = mix(base, p.block, tint + fade);
            let c = mix(
                layer,
                p.shine,
                if p.dark { 0.036 * (1. - y) } else { 0.023 },
            );
            mix(base, c, 0.5 - d * u)
        });
        self.stroke(q, r, 0.9, p.shine, if p.dark { 0.12 } else { 0.36 });
    }
    pub fn card(&mut self, rect: Box4, color: u32, alpha: f32) {
        let q = rect.map(|n| n as f32);
        let p = self.p;
        let r = if q[3] > 100. { 23. } else { 20. };
        self.shadow(q, r, 4., 12., p.shadow, if p.dark { 0.12 } else { 0.026 });
        self.fill(q, r, color, alpha);
        self.stroke(q, r, 0.85, p.shine, if p.dark { 0.055 } else { 0.32 });
    }
    pub fn rule(&mut self, x: i32, y: i32, w: i32) {
        let u = self.unit();
        let t = (y as f32 * u).round() / u;
        self.fill(
            [x as f32, t, w as f32, 1. / u.max(1.)],
            0.,
            self.p.line,
            if self.p.dark { 0.54 } else { 0.38 },
        );
    }
    pub fn dot(&mut self, x: f32, y: f32, r: f32, c: u32, a: f32) {
        self.fill([x - r, y - r, r * 2., r * 2.], r, c, a);
    }
    pub fn line(&mut self, p0: [f32; 2], p1: [f32; 2], width: f32, c: u32, alpha: f32) {
        let [x, y] = p0;
        let [tx, ty] = p1;
        let r = width * 0.5;
        let m = r + 1.5;
        let u = self.unit();
        let dx = tx - x;
        let dy = ty - y;
        let inv = 1. / (dx * dx + dy * dy).max(0.00001);
        self.map(
            [
                x.min(tx) - m,
                y.min(ty) - m,
                dx.abs() + 2. * m,
                dy.abs() + 2. * m,
            ],
            |sx, sy, base| {
                let t = (((sx - x) * dx + (sy - y) * dy) * inv).clamp(0., 1.);
                let rx = sx - (x + t * dx);
                let ry = sy - (y + t * dy);
                let d = (rx * rx + ry * ry).sqrt();
                mix(base, c, (0.5 + (r - d) * u).clamp(0., 1.) * alpha)
            },
        )
    }
}
