//! 从窗口使用的同一套矢量标识生成 Windows 多尺寸图标。仅开发期运行。
//! cargo test --locked --bin lan-mcp export_app_icon -- --ignored
use super::{Palette, Surface, paint::mix};

fn icon(side: usize) -> Vec<u8> {
    // DIB 的透明度为直通 Alpha，GDI 资源在缩小时使用四倍采样的圆角。
    let n = side * 4;
    let mut s = Surface::new(n as i32, n as i32, 96, Palette::new(false));
    let unit = n as f32;
    s.map([0., 0., unit, unit], |x, y, _| {
        let f = (x + 1.3 * y) / (unit * 2.3);
        mix(0xfafffb, 0xa6ccb8, f * f)
    });
    s.mark(unit * 0.17, unit * 0.17, unit * 0.66);
    let mut out = vec![];
    for v in [40, side as u32, side as u32 * 2, 0x200001, 0, 0, 0, 0, 0, 0] {
        out.extend(v.to_le_bytes());
    }
    let mut and = vec![0u8; side.div_ceil(32) * 4 * side];
    for row in 0..side {
        for x in 0..side {
            let mut sum = [0u32; 4];
            for i in 0..16 {
                let xx = x * 4 + i % 4;
                let yy = (side - row - 1) * 4 + i / 4;
                let dx = ((xx as f32 + 0.5) / unit - 0.5).abs();
                let dy = ((yy as f32 + 0.5) / unit - 0.5).abs();
                let d = (dx - 0.249).max(0.).powi(2) + (dy - 0.249).max(0.).powi(2);
                if d <= 0.225 * 0.225 {
                    let color = s.pixels[yy * n + xx];
                    sum[0] += color & 255;
                    sum[1] += (color >> 8) & 255;
                    sum[2] += (color >> 16) & 255;
                    sum[3] += 1;
                }
            }
            let count = sum[3].max(1);
            if sum[3] == 0 {
                and[row * side.div_ceil(32) * 4 + x / 8] |= 0x80 >> (x % 8);
            }
            out.extend([
                (sum[0] / count) as u8,
                (sum[1] / count) as u8,
                (sum[2] / count) as u8,
                ((sum[3] * 255 + 8) / 16) as u8,
            ]);
        }
    }
    out.extend(and);
    out
}
#[test]
#[ignore = "仅在更新品牌图标时手动生成资源"]
fn export_app_icon() {
    let sizes = [16, 20, 24, 32, 40, 48, 64];
    let mut file = vec![0, 0, 1, 0, sizes.len() as u8, 0];
    let mut entries = vec![];
    for size in sizes {
        let offset = 6 + 16 * sizes.len() + entries.len();
        let pixels = icon(size);
        file.extend([size as u8, size as u8, 0, 0, 1, 0, 32, 0]);
        file.extend((pixels.len() as u32).to_le_bytes());
        file.extend((offset as u32).to_le_bytes());
        entries.extend(pixels);
    }
    file.extend(entries);
    let root = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
        .parent()
        .unwrap()
        .join("build/rust/screens");
    std::fs::create_dir_all(&root).unwrap();
    std::fs::write(root.join("remote.ico"), file).unwrap();
}
