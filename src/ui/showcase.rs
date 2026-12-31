use super::*;
use crate::engine::{Item, SERIF, showcase::Gallery};
// Translate the name list with the scroll position. No timer runs at rest.
pub(super) fn draw(
    c: &mut Canvas,
    doc: &Document,
    g: &Gallery,
    layout: &Layout,
    s: Screen,
    dy: i32,
) {
    let scroll = s.bar() - dy;
    let center = (s.bar() + s.h) / 2;
    let Some((b, id)) = layout
        .visible(scroll, scroll + s.view())
        .filter_map(|b| {
            let Item::Image { id, .. } = doc.items[b.item as usize] else {
                return None;
            };
            let idx = id as usize / 2;
            (idx < g.names.len() && id % 2 == 0).then_some((b, idx))
        })
        .min_by_key(|(b, _)| (b.y + b.height / 2 + dy - center).abs())
    else {
        return;
    };
    let w = s.w - s.px(12) - 2 * (b.x + b.width) - 6;
    if w < 40 {
        return;
    }
    let size = (w / 5).clamp(16, 58).min(s.px(58));
    let step = (s.view() * 15 / 100).max(size + 10);
    let offset = b.y + b.height / 2 + dy - center;
    let base = center + offset * step / (s.view() * 92 / 100).max(1);
    let fade =
        (1. - (offset.abs() as f32 / s.view().max(1) as f32 - 0.26).max(0.) * 2.6).clamp(0., 1.);
    for (i, name) in g
        .names
        .iter()
        .enumerate()
        .take(id + 3)
        .skip(id.saturating_sub(2))
    {
        let y = base + (i as i32 - id as i32) * step;
        let k = (1. - (y - center).abs() as f32 / step as f32).max(0.);
        let ink = mix(0xf5f5ee, 0x16140f, fade * (0.08 + 0.92 * k * k));
        let rect = rect(b.x + b.width + 3, y - size, w, 2 * size);
        let len = name.chars().count().max(1) as i32;
        c.text(
            rect,
            name,
            size.min(w * 17 / (10 * len)).max(11),
            SERIF,
            ink,
        );
    }
}
