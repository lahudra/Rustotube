//! Private per-realm software surfaces. No handles, pointers or file names in JS.
use base64::prelude::*;
use serde_json::Value;
use std::collections::HashMap;
use tiny_skia::{BlendMode, ColorU8, FillRule, Paint, Pixmap, Stroke, StrokeDash, Transform};

#[derive(Default)]
pub(super) struct Surfaces(HashMap<u32, Pixmap>);
impl Surfaces {
    pub(super) fn command(&mut self, id: u32, w: u32, h: u32, raw: String) -> Option<String> {
        if raw == "release" {
            self.0.remove(&id);
            return Some(String::new());
        }
        if raw.len() > 384 * 1024 || w > 4096 || h > 4096 || w * h > 1024 * 1024 {
            return None;
        }
        if self
            .0
            .get(&id)
            .is_none_or(|p| p.width() != w || p.height() != h)
        {
            self.0.remove(&id);
            if self.0.len() >= 48
                || self.0.values().map(|p| p.data().len()).sum::<usize>() + (w * h * 4) as usize
                    > 8 * 1024 * 1024
            {
                return None;
            }
            self.0.insert(id, Pixmap::new(w, h)?);
        }
        let p = self.0.get_mut(&id)?;
        if raw == "png" {
            let bytes = p.encode_png().ok()?;
            return (bytes.len() < 512 * 1024).then(|| BASE64_STANDARD.encode(bytes));
        }
        let v: Value = serde_json::from_str(&raw).ok()?;
        let op = v[0].as_str()?;
        if matches!(op, "get" | "put") {
            let x = i32::try_from(v[1].as_i64()?).ok()?;
            let y = i32::try_from(v[2].as_i64()?).ok()?;
            let a = u32::try_from(v[3].as_u64()?).ok()?;
            let b = u32::try_from(v[4].as_u64()?).ok()?;
            if a == 0 || b == 0 || a.checked_mul(b)? > 65536 {
                return None;
            }
            let mut data = if op == "put" {
                BASE64_STANDARD.decode(v[5].as_str()?).ok()?
            } else {
                vec![0; (a * b * 4) as usize]
            };
            if data.len() != (a * b * 4) as usize {
                return None;
            }
            for (i, c) in data.as_chunks_mut::<4>().0.iter_mut().enumerate() {
                let px = x.saturating_add((i as u32 % a) as i32) as u32;
                let py = y.saturating_add((i as u32 / a) as i32) as u32;
                if px >= w || py >= h {
                    continue;
                }
                let dest = &mut p.pixels_mut()[(py * w + px) as usize];
                if op == "put" {
                    *dest = ColorU8::from_rgba(c[0], c[1], c[2], c[3]).premultiply()
                } else {
                    let u = dest.demultiply();
                    c.copy_from_slice(&[u.red(), u.green(), u.blue(), u.alpha()])
                }
            }
            return Some(if op == "get" {
                BASE64_STANDARD.encode(data)
            } else {
                String::new()
            });
        }
        let path = v[1].as_str()?;
        if path.len() > 32768 {
            return None;
        }
        let path = crate::engine::svg::outline(path, &mut 1024)?;
        if path
            .points()
            .iter()
            .any(|p| !(p.x.abs() <= 32768. && p.y.abs() <= 32768.))
        {
            return None;
        }
        let col = v[2].as_str()?.parse::<svgtypes::Color>().ok()?;
        let mut paint = Paint::default();
        paint.set_color_rgba8(
            col.red,
            col.green,
            col.blue,
            (col.alpha as f64 * v[3].as_f64()?.clamp(0., 1.)) as u8,
        );
        paint.blend_mode = match v[4].as_str()? {
            "clear" => BlendMode::Clear,
            "screen" => BlendMode::Screen,
            "multiply" => BlendMode::Multiply,
            "copy" => BlendMode::Source,
            "destination-over" => BlendMode::DestinationOver,
            "destination-out" => BlendMode::DestinationOut,
            "lighter" => BlendMode::Plus,
            _ => BlendMode::SourceOver,
        };
        let matrix: Vec<f32> = serde_json::from_value(v[5].clone()).ok()?;
        let [a, b, c, d, e, f] = matrix[..] else {
            return None;
        };
        if !matrix.iter().all(|x| x.abs() <= 32768.) || [a, b, c, d].iter().any(|x| x.abs() > 64.) {
            return None;
        }
        let ts = Transform::from_row(a, b, c, d, e, f);
        if op == "stroke" {
            let mut pen = Stroke {
                width: v[6].as_f64()?.clamp(0.01, 256.) as _,
                ..Default::default()
            };
            let dash: Vec<f32> = serde_json::from_value(v[7].clone()).ok()?;
            if !dash.is_empty() {
                if dash.len() > 64
                    || !dash.len().is_multiple_of(2)
                    || !dash.iter().all(|x| (0.5..=32768.).contains(x))
                {
                    return None;
                }
                // Bound expansion of long paths into individual dash segments.
                let length: f32 = path
                    .points()
                    .windows(2)
                    .map(|pair| (pair[0].x - pair[1].x).abs() + (pair[0].y - pair[1].y).abs())
                    .sum();
                if length > 16384. {
                    return None;
                }
                pen.dash = StrokeDash::new(dash, v[8].as_f64()?.clamp(-32768., 32768.) as f32)
            }
            p.stroke_path(&path, &paint, &pen, ts, None)
        } else {
            p.fill_path(
                &path,
                &paint,
                if op == "evenodd" {
                    FillRule::EvenOdd
                } else {
                    FillRule::Winding
                },
                ts,
                None,
            )
        }
        Some(String::new())
    }
}
