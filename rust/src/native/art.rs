//! 在进程内绘制低频雾色和几何纹理。只用程序自身的像素，不读取桌面。
use super::{
    HEIGHT, WIDTH,
    paint::{Palette, Surface, mix},
};

fn falloff(x: f32, y: f32, rx: f32, ry: f32) -> f32 {
    (1. - (x / rx).powi(2) - (y / ry).powi(2))
        .clamp(0., 1.)
        .powi(2)
}
fn smooth(d: f32) -> f32 {
    let t = d.clamp(0., 1.);
    t * t * (3. - 2. * t)
}
fn fog(p: Palette, x: f32, y: f32) -> u32 {
    let mut c = mix(
        p.pick(0x9cafaa, 0x32534a),
        p.pick(0x738c83, 0x142d27),
        y / HEIGHT as f32,
    );
    for (cx, cy, rx, ry, day, night, alpha) in [
        (164., 91., 510., 350., 0xb1c1b8, 0x627d71, 0.53),
        (713., 13., 337., 599., 0x7d9689, 0x18352e, 0.76),
        (417., 432., 387., 298., 0x44665b, 0x091f1c, 0.75),
        (56., 461., 409., 226., 0xa6b8ab, 0x446356, 0.71),
        (647., 231., 335., 187., 0xbecac0, 0x3a5349, 0.55),
        (733., 513., 285., 145., 0x365d50, 0x011916, 0.72),
    ] {
        c = mix(
            c,
            p.pick(day, night),
            alpha * falloff(x - cx, y - cy, rx, ry),
        );
    }
    // 磨砂层外侧仍能看见一些形状，玻璃下方只保留散射光。
    let deep = p.pick(0x28493e, 0x001713);
    let glow = p.pick(0xe0e9df, 0x749b8d);
    for (cx, cy, rx, ry, soft, color, a) in [
        (104., 44., 70., 3., 22., deep, 0.23),
        (67., 111., 32., 3., 23., deep, 0.14),
        (112., 200., 112., 58., 27., glow, 0.28),
        (705., 58., 36., 21., 20., glow, 0.18),
        (617., 151., 75., 6., 37., deep, 0.16),
        (588., 209., 146., 4., 31., deep, 0.10),
        (557., 548., 119., 19., 43., deep, 0.38),
        (300., 574., 35., 12., 37., deep, 0.24),
        (49., 502., 78., 37., 32., glow, 0.27),
    ] {
        let dx = ((x - cx).abs() - rx).max(0.);
        let dy = ((y - cy).abs() - ry).max(0.);
        let d = (dx * dx + dy * dy).sqrt();
        c = mix(c, color, a * smooth(1. - d / soft));
    }
    c
}

impl Surface {
    pub(super) fn wallpaper(&mut self) {
        const STEP: usize = 5;
        let cols = WIDTH as usize / STEP + 3;
        let rows = HEIGHT as usize / STEP + 3;
        let mesh: Vec<_> = (0..cols * rows)
            .map(|n| {
                fog(
                    self.p,
                    ((n % cols) * STEP) as f32,
                    ((n / cols) * STEP) as f32,
                )
            })
            .collect();
        let unit = self.unit();
        let mut line = vec![0; cols];
        for (iy, row) in self.pixels.chunks_exact_mut(self.w as usize).enumerate() {
            let sy = iy as f32 / unit / STEP as f32;
            let offset = sy as usize * cols;
            let f = sy.fract();
            for (i, color) in line.iter_mut().enumerate() {
                *color = mix(mesh[offset + i], mesh[offset + i + cols], f);
            }
            for (ix, color) in row.iter_mut().enumerate() {
                let sx = ix as f32 / unit / STEP as f32;
                *color = mix(line[sx as usize], line[sx as usize + 1], sx.fract());
            }
        }
    }
    // 取自参考样式的方格纹样，仅为装饰，不表示验证码、连接质量或安全等级。
    pub(super) fn mosaic(&mut self, x: f32, y: f32, side: f32, client: bool) {
        let p = self.p;
        let colors = if p.dark {
            [0x25473e, 0x355e52, 0x508476, 0x74ac97, 0x94d0b7, 0xc4f7df]
        } else {
            [0xd0dbd6, 0xabc3b9, 0x83a497, 0x5e8979, 0x306454, 0x0f4b3c]
        };
        let cells = [
            [4, 5, 2, 4, 1],
            [1, 1, 1, 5, 4],
            [0, 4, 4, 3, 1],
            [5, 4, 0, 1, 5],
            [5, 0, 4, 2, 2],
        ];
        let gap = side * 0.028;
        let size = (side - gap * 4.) / 5.;
        let step = size + gap;
        for (j, row) in cells.iter().enumerate() {
            for (i, &value) in row.iter().enumerate() {
                let (a, b) = if client { (4 - j, i) } else { (i, j) };
                let rect = [x + step * a as f32, y + step * b as f32, size, size];
                self.fill(rect, size * 0.18, colors[value], 1.);
                self.stroke(rect, size * 0.18, 0.65, p.shine, 0.18);
            }
        }
    }
    // 标识和任务栏图标共用同一几何轮廓。
    pub(super) fn mark(&mut self, x: f32, y: f32, size: f32) {
        let p = self.p;
        let step = size * 0.36;
        let cell = size * 0.28;
        for (row, items) in [[1, 3, 0], [3, 2, 3], [0, 3, 1]].iter().enumerate() {
            for (col, &level) in items.iter().enumerate() {
                if level == 0 {
                    continue;
                }
                let c = match level {
                    1 => p.pick(0x73a690, 0x5f9e89),
                    2 => p.pick(0x39785e, 0xa1d7bf),
                    _ => p.ink,
                };
                self.fill(
                    [x + step * col as f32, y + step * row as f32, cell, cell],
                    cell * 0.28,
                    c,
                    1.,
                );
            }
        }
    }
}
