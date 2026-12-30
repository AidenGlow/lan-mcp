//! 用同一个 24 单位网格画线形图标，不依赖额外字体。
use super::paint::Surface;

#[derive(Copy, Clone, PartialEq, Eq)]
pub enum Icon {
    Blank,
    Monitor,
    Laptop,
    Wifi,
    Refresh,
    Folder,
    Pen,
    Radio,
    Terminal,
    Braces,
    Arrow,
    Left,
    Right,
    Down,
    Moon,
    Sun,
    Minus,
    Close,
    Plus,
    Shield,
    Timer,
    Key,
    Check,
    Launch,
    Lock,
    Alert,
    Stop,
    User,
    History,
    CopyText,
    Pause,
    Play,
}
use Icon::*;

impl Surface {
    pub fn icon(&mut self, kind: Icon, x: f32, y: f32, size: f32, c: u32) {
        let k = size / 24.;
        let l = x - size / 2.;
        let t = y - size / 2.;
        let a = 1.85 * k;
        let path = |s: &mut Surface, pts: &[(f32, f32)]| {
            for pair in pts.windows(2) {
                let ((x0, y0), (x1, y1)) = (pair[0], pair[1]);
                s.line([l + x0 * k, t + y0 * k], [l + x1 * k, t + y1 * k], a, c, 1.);
            }
        };
        let outline = |s: &mut Surface, [x, y, w, h]: [f32; 4], r: f32| {
            s.stroke(
                [
                    l + k * x - a * 0.5,
                    t + k * y - a * 0.5,
                    k * w + a,
                    k * h + a,
                ],
                k * r + a * 0.5,
                a,
                c,
                1.,
            );
        };
        let dot =
            |s: &mut Surface, x: f32, y: f32, r: f32| s.dot(l + k * x, t + k * y, r * k, c, 1.);
        let arc = |s: &mut Surface, x: f32, y: f32, r: f32, start: f32, end: f32| {
            let (sn, cs) = start.sin_cos();
            let mut last = (x + cs * r, y + sn * r);
            let count = ((end - start).abs() * r * 0.6).ceil() as i32;
            for i in 1..=count {
                let theta = start + (end - start) * i as f32 / count as f32;
                let (sn, cs) = theta.sin_cos();
                let current = (x + cs * r, y + sn * r);
                path(s, &[last, current]);
                last = current;
            }
        };
        let pi = std::f32::consts::PI;
        match kind {
            Blank => (),
            CopyText => {
                outline(self, [8., 8., 13., 13.], 2.5);
                path(
                    self,
                    &[
                        (5., 16.),
                        (3., 16.),
                        (3., 5.),
                        (5., 3.),
                        (16., 3.),
                        (16., 5.),
                    ],
                );
            }
            History => {
                arc(self, 12.5, 12., 8.5, -pi * 0.85, pi * 0.89);
                path(self, &[(3., 4.), (3., 9.), (8., 9.)]);
                path(self, &[(12.5, 7.5), (12.5, 12.), (16., 14.5)]);
            }
            Pause => {
                path(self, &[(8., 5.), (8., 19.)]);
                path(self, &[(16., 5.), (16., 19.)]);
            }
            Play => path(self, &[(7., 4.), (20., 12.), (7., 20.), (7., 4.)]),
            Monitor => {
                outline(self, [2.5, 4., 19., 13.], 2.);
                path(self, &[(12., 17.), (12., 20.5)]);
                path(self, &[(8.5, 20.5), (15.5, 20.5)]);
            }
            Laptop => {
                outline(self, [4., 4.5, 16., 12.5], 2.);
                path(
                    self,
                    &[
                        (4., 16.5),
                        (1.5, 19.),
                        (2.8, 20.),
                        (21.2, 20.),
                        (22.5, 19.),
                        (20., 16.5),
                    ],
                );
            }
            Wifi => {
                for r in [6., 11., 16.] {
                    arc(self, 12., 20., r, -2.28, -0.86);
                }
                dot(self, 12., 19.5, 1.5);
            }
            Refresh => {
                arc(self, 12., 12., 8.1, -2.99, -0.45);
                arc(self, 12., 12., 8.1, 0.15, pi - 0.45);
                path(self, &[(19.7, 3.5), (19.7, 8.5), (14.7, 8.5)]);
                path(self, &[(4.3, 20.5), (4.3, 15.5), (9.3, 15.5)]);
            }
            Folder => {
                path(
                    self,
                    &[
                        (2.5, 9.),
                        (2.5, 6.),
                        (3., 4.7),
                        (4.4, 4.),
                        (9.2, 4.),
                        (12., 6.8),
                        (19.5, 6.8),
                        (21., 7.4),
                        (21.5, 8.7),
                        (21.5, 18.),
                        (21., 19.4),
                        (19.5, 20.),
                        (4.5, 20.),
                        (3., 19.4),
                        (2.5, 18.),
                        (2.5, 9.),
                    ],
                );
            }
            Pen => {
                path(
                    self,
                    &[
                        (4., 15.),
                        (15.7, 3.3),
                        (17.3, 2.9),
                        (18.7, 3.5),
                        (20.5, 5.3),
                        (21., 7.),
                        (20.5, 8.),
                        (9., 19.5),
                        (3., 21.),
                        (4., 15.),
                    ],
                );
                path(self, &[(14., 5.), (19., 10.)]);
            }
            Radio => {
                dot(self, 12., 12., 2.35);
                for r in [6., 10.] {
                    arc(self, 12., 12., r, -0.85, 0.85);
                    arc(self, 12., 12., r, pi - 0.85, pi + 0.85);
                }
            }
            Terminal => {
                outline(self, [2., 4., 20., 16.], 3.);
                path(self, &[(7., 9.), (10., 12.), (7., 15.)]);
                path(self, &[(13., 15.), (17., 15.)]);
            }
            Braces => {
                for i in [1., -1.] {
                    let pts = [
                        (9., 3.),
                        (7., 3.2),
                        (5.8, 4.9),
                        (5.8, 9.7),
                        (4.8, 11.4),
                        (3., 12.),
                        (4.8, 12.6),
                        (5.8, 14.3),
                        (5.8, 19.),
                        (7., 20.7),
                        (9., 21.),
                    ];
                    path(self, &pts.map(|(x, y)| (12. + i * (x - 12.), y)));
                }
                dot(self, 12., 12., 1.5);
            }
            Arrow => {
                path(self, &[(3.5, 12.), (20.5, 12.)]);
                path(self, &[(14., 5.5), (20.5, 12.), (14., 18.5)]);
            }
            Left => path(self, &[(15., 5.5), (8.5, 12.), (15., 18.5)]),
            Right => path(self, &[(9., 5.5), (15.5, 12.), (9., 18.5)]),
            Down => path(self, &[(6., 9.5), (12., 15.5), (18., 9.5)]),
            Moon => {
                arc(self, 12., 12., 9., 0.3, 4.44);
                arc(self, 17.4, 6.7, 8.6, 1.19, 3.55);
            }
            Sun => {
                outline(self, [7., 7., 10., 10.], 5.);
                for i in 0..8 {
                    let (sn, cs) = (i as f32 * pi / 4.).sin_cos();
                    path(
                        self,
                        &[
                            (12. + cs * 8., 12. + sn * 8.),
                            (12. + cs * 10.5, 12. + sn * 10.5),
                        ],
                    );
                }
            }
            Minus => path(self, &[(5., 12.), (19., 12.)]),
            Close => {
                path(self, &[(5.5, 5.5), (18.5, 18.5)]);
                path(self, &[(18.5, 5.5), (5.5, 18.5)]);
            }
            Plus => {
                path(self, &[(4., 12.), (20., 12.)]);
                path(self, &[(12., 4.), (12., 20.)]);
            }
            Shield => {
                path(
                    self,
                    &[
                        (12., 2.),
                        (20., 5.),
                        (20., 11.),
                        (19., 15.5),
                        (16.5, 19.),
                        (12., 22.),
                        (7.5, 19.),
                        (5., 15.5),
                        (4., 11.),
                        (4., 5.),
                        (12., 2.),
                    ],
                );
                path(self, &[(8.6, 11.7), (11., 14.2), (15.5, 9.4)]);
            }
            Timer => {
                outline(self, [3., 3., 18., 18.], 9.);
                path(self, &[(12., 6.5), (12., 12.), (15., 14.)]);
            }
            Key => {
                outline(self, [2., 8., 8., 8.], 4.);
                path(self, &[(10., 12.), (21.5, 12.), (21.5, 15.5)]);
                path(self, &[(17.5, 12.), (17.5, 14.5)]);
            }
            Check => path(self, &[(4., 12.), (9.5, 17.5), (20., 6.5)]),
            Launch => {
                path(self, &[(13., 4.), (20., 4.), (20., 11.)]);
                path(self, &[(20., 4.), (10., 14.)]);
                path(
                    self,
                    &[
                        (10., 5.),
                        (5.5, 5.),
                        (4., 6.5),
                        (4., 18.5),
                        (5.5, 20.),
                        (17.5, 20.),
                        (19., 18.5),
                        (19., 14.),
                    ],
                );
            }
            Lock => {
                outline(self, [4.5, 10., 15., 11.], 2.5);
                arc(self, 12., 8., 4.8, pi, 2. * pi);
                path(self, &[(7.2, 8.), (7.2, 10.)]);
                path(self, &[(16.8, 8.), (16.8, 10.)]);
                path(self, &[(12., 14.5), (12., 16.8)]);
            }
            Alert => {
                outline(self, [2.5, 2.5, 19., 19.], 9.5);
                path(self, &[(12., 7.5), (12., 13.)]);
                dot(self, 12., 16.6, 1.15);
            }
            Stop => self.fill([l + k * 5., t + k * 5., k * 14., k * 14.], k * 2.5, c, 1.),
            User => {
                outline(self, [8., 3.5, 8., 8.], 4.);
                path(
                    self,
                    &[
                        (4., 20.),
                        (4.4, 17.8),
                        (5.8, 16.),
                        (8., 15.),
                        (16., 15.),
                        (18.2, 16.),
                        (19.6, 17.8),
                        (20., 20.),
                    ],
                );
            }
        }
    }
}
