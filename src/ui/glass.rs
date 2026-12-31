//! Quiet, flat paper landscape. No persistent bitmap, wallpaper file or
//! desktop capture. Only the small controls need edge/shadow compositing.
use super::{chrome::Screen, draw::*};
use windows_sys::Win32::Foundation::RECT;
pub struct Glass {
    palette: [u32; 7],
}
fn smooth(t: f32) -> f32 {
    let t = t.clamp(0., 1.);
    t * t * (3. - 2. * t)
}
impl Glass {
    pub fn new(dark: bool) -> Self {
        Self {
            palette: if dark {
                [
                    0x111419, 0xc8d6e9, 0x283444, 0x222e3e, 0x1c2736, 0x17202c, 0x0e141e,
                ]
            } else {
                [
                    0xeff3f7, 0xf7dcc5, 0xdbe5ef, 0xc4d6e5, 0x9fb8cf, 0x7492af, 0x496782,
                ]
            },
        }
    }
    pub fn wallpaper(&self, c: &Canvas, s: Screen, dirty: RECT) {
        let [sky, sun, haze, far, mid, hill, front] = self.palette;
        c.fill(dirty, sky);
        let height = (s.view() * 34 / 100)
            .min(s.px(320))
            .min(s.view() - s.px(285))
            .max(1);
        let top = s.h - height;
        if dirty.bottom < top {
            return;
        }
        let xy = |(x, y): (i32, i32)| (x * s.w / 1200, top + y * height / 260);
        let land = |points: &[(i32, i32)], color| {
            c.poly(&points.iter().copied().map(xy).collect::<Vec<_>>(), color)
        };
        let (cx, cy) = xy((976, 65));
        let radius = (height * 51 / 260).min(s.w / 18);
        c.rounded(
            rect(cx - radius, cy - radius, radius * 2, radius * 2),
            radius,
            sun,
        );
        land(
            &[
                (0, 75),
                (125, 98),
                (250, 78),
                (308, 90),
                (390, 63),
                (425, 54),
                (458, 65),
                (474, 63),
                (573, 97),
                (707, 70),
                (762, 74),
                (894, 40),
                (913, 46),
                (936, 47),
                (967, 63),
                (1004, 70),
                (1100, 44),
                (1200, 69),
                (1200, 260),
                (0, 260),
            ],
            haze,
        );
        land(
            &[
                (0, 38),
                (46, 51),
                (86, 50),
                (114, 55),
                (182, 74),
                (235, 80),
                (296, 99),
                (377, 107),
                (423, 121),
                (540, 96),
                (579, 91),
                (686, 111),
                (741, 106),
                (831, 84),
                (865, 86),
                (890, 89),
                (967, 107),
                (1033, 96),
                (1143, 76),
                (1200, 70),
                (1200, 260),
                (0, 260),
            ],
            far,
        );
        land(
            &[
                (0, 103),
                (195, 128),
                (345, 103),
                (387, 101),
                (465, 109),
                (562, 137),
                (612, 141),
                (727, 128),
                (891, 137),
                (975, 107),
                (1016, 99),
                (1049, 90),
                (1060, 91),
                (1090, 78),
                (1163, 51),
                (1200, 49),
                (1200, 260),
                (0, 260),
            ],
            mid,
        );
        land(
            &[
                (0, 69),
                (76, 84),
                (125, 107),
                (154, 112),
                (190, 125),
                (286, 135),
                (350, 148),
                (443, 158),
                (556, 186),
                (646, 185),
                (735, 173),
                (788, 164),
                (859, 158),
                (964, 132),
                (1002, 131),
                (1050, 122),
                (1132, 115),
                (1200, 97),
                (1200, 260),
                (0, 260),
            ],
            hill,
        );
        land(
            &[
                (0, 143),
                (87, 161),
                (166, 167),
                (232, 180),
                (380, 196),
                (512, 222),
                (603, 222),
                (710, 205),
                (790, 198),
                (935, 176),
                (1010, 175),
                (1122, 152),
                (1200, 130),
                (1200, 260),
                (0, 260),
            ],
            front,
        );
    }
    pub fn patch(c: &Canvas, r: RECT, pixel: impl Fn(i32, i32) -> u32) {
        let w = r.right - r.left;
        let h = r.bottom - r.top;
        if w <= 0 || h <= 0 {
            return;
        }
        // Limit transient memory even on a high-DPI display.
        let rows = (65536 / w).max(1).min(h);
        let mut buf = Vec::with_capacity((w * rows) as usize);
        for y in (r.top..r.bottom).step_by(rows as usize) {
            buf.clear();
            let end = (y + rows).min(r.bottom);
            for j in y..end {
                for i in r.left..r.right {
                    buf.push(pixel(i, j))
                }
            }
            c.image(rect(r.left, y, w, end - y), w, end - y, &buf)
        }
    }
    pub fn bar(g: Option<&Self>, c: &Canvas, s: Screen, r: RECT, dark: bool) {
        let base = if dark {
            0x17191e
        } else {
            g.map_or(0xf6f6f7, |g| mix(g.palette[0], WHITE, 0.38))
        };
        c.fill(r, base);
        if r.right < s.w - s.px(84) {
            return;
        }
        Self::patch(
            c,
            rect(s.w - s.px(84), s.px(20), s.px(84), s.px(20)),
            |x, y| {
                let lights = [(24, 0xff5f57), (68, 0xffbd2e), (46, 0x28c840)];
                if y < s.px(21) || y > s.px(39) {
                    return base;
                }
                for (cx, color) in lights {
                    let dx = x as f32 + 0.5 - (s.w - s.px(cx)) as f32;
                    let dy = y as f32 + 0.5 - s.px(30) as f32;
                    let d = dx.hypot(dy) - s.px(7) as f32;
                    if d < 0.5 {
                        let edge = mix(color, 0x442434, 0.18 * (1.4 + d).clamp(0., 1.));
                        return mix(base, edge, 0.5 - d);
                    }
                }
                base
            },
        )
    }
    pub fn shape(&self, c: &Canvas, s: Screen, r: RECT, rad: i32, tint: u32, alpha: f32) {
        let (cx, cy) = (
            (r.left + r.right) as f32 / 2.,
            (r.top + r.bottom) as f32 / 2.,
        );
        let (w, h) = (
            (r.right - r.left) as f32 / 2.,
            (r.bottom - r.top) as f32 / 2.,
        );
        let radius = (rad as f32).min(w).min(h);
        let shadow = s.px(10);
        Self::patch(c, inset(r, -shadow), |x, y| {
            let (dx, dy) = (x as f32 + 0.5 - cx, y as f32 + 0.5 - cy);
            let (ax, ay) = (dx.abs() - w + radius, dy.abs() - h + radius);
            let dist = ax.max(0.).hypot(ay.max(0.)) + ax.max(ay).min(0.) - radius;
            let mut base = self.palette[0];
            if dist > -0.5 {
                base = mix(
                    base,
                    0x394452,
                    0.12 * smooth(1. - dist / shadow as f32) * (0.75 + dy / h * 0.3),
                );
                if dist > 0.5 {
                    return base;
                }
            }
            let v = (dy / h + 1.) * 0.5;
            let mut color = mix(self.palette[0], tint, alpha);
            color = mix(
                color,
                if tint == WHITE { WHITE } else { 0x424955 },
                (1.5 + dist).clamp(0., 1.) * (0.82 - 0.57 * v),
            );
            mix(base, color, 0.5 - dist)
        });
    }
}
