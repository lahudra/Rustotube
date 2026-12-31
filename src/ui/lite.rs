use super::*;
use crate::engine::{BOLD, lite::Filters};
fn parts(r: RECT, scale: i32) -> [RECT; 5] {
    let p = |x: i32| (x * scale + 50) / 100;
    let w = r.right - r.left;
    let split = (w - p(92)).max(w / 2);
    let top = r.top + p(49);
    let region = (w * 56 / 100).min(p(180));
    [
        rect(r.left, r.top, split, p(40)),
        rect(r.left + split + p(5), r.top, w - split - p(5), p(40)),
        rect(r.left, top, region, p(40)),
        rect(
            r.left + region + p(6),
            top,
            (w - region - p(6)).min(p(150)),
            p(40),
        ),
        rect(r.left, top + p(54), p(122).min(w), p(39)),
    ]
}
pub(super) fn field(r: RECT, scale: i32) -> RECT {
    inset(parts(r, scale)[0], scale * 8 / 100)
}
pub(super) fn draw(c: &mut Canvas, r: RECT, f: &Filters, edit: HWND) {
    let scale = c.scale;
    let p = |x: i32| (x * scale + 50) / 100;
    let [q, submit, reg, time, next] = parts(r, scale);
    for b in [q, reg, time] {
        c.rounded(b, p(20), 0x656565);
        c.rounded(inset(b, 1), p(19), 0x191919);
    }
    if unsafe { IsWindowVisible(edit) } == 0 {
        c.left(inset(q, p(12)), &read_text(edit), p(16), 0, WHITE)
    }
    c.rounded(submit, p(20), 0x76b9ed);
    c.text(submit, "Search", p(14), BOLD, 0x0f171c);
    for (i, b) in [reg, time].into_iter().enumerate() {
        let mut t = inset(b, p(10));
        t.right -= p(22);
        c.left(t, &f.options[i][f.selected[i]].1, p(14), 0, WHITE);
        let x = b.right - p(19);
        let y = (b.top + b.bottom) / 2;
        c.poly(
            &[(x - p(5), y - p(2)), (x + p(5), y - p(2)), (x, y + p(3))],
            0x999999,
        );
    }
    if f.next.is_some() {
        c.rounded(next, p(20), 0x303030);
        c.text(next, "Next Page  ›", p(14), 0, WHITE)
    }
}
impl Browser {
    pub(super) fn lite_click(&mut self, x: i32, y: i32) -> bool {
        let Some(b) = self.form_box() else {
            return false;
        };
        let r = rect(
            b.x,
            self.screen.bar() + b.y - self.scroll,
            b.width,
            b.height,
        );
        let [q, submit, reg, time, next] = parts(r, self.scale());
        if contains(q, x, y) {
            return false;
        }
        if contains(submit, x, y) {
            self.act(Action::Submit);
            return true;
        }
        let edit = self.search;
        let Some(f) = self.page.as_mut().and_then(|d| d.filters.as_mut()) else {
            return false;
        };
        if contains(next, x, y) {
            if let Some(url) = f.next.clone() {
                self.visit(url)
            }
            return true;
        }
        for (i, b) in [reg, time].into_iter().enumerate() {
            if !contains(b, x, y) {
                continue;
            }
            let selected = unsafe {
                let menu = CreatePopupMenu();
                if menu.is_null() {
                    return true;
                }
                for (j, (_, title)) in f.options[i].iter().enumerate() {
                    AppendMenuW(
                        menu,
                        if j == f.selected[i] {
                            MF_CHECKED
                        } else {
                            MF_STRING
                        },
                        j + 1,
                        wide(&title.replace('&', "&&")).as_ptr(),
                    );
                }
                let mut at = POINT {
                    x: b.left,
                    y: b.bottom,
                };
                ClientToScreen(self.hwnd, &mut at);
                let n = TrackPopupMenu(
                    menu,
                    TPM_RETURNCMD | TPM_NONOTIFY,
                    at.x,
                    at.y,
                    0,
                    self.hwnd,
                    null(),
                );
                DestroyMenu(menu);
                n as usize
            };
            if selected > 0 && selected <= f.options[i].len() {
                f.selected[i] = selected - 1;
                let url = f.target(&read_text(edit), None);
                self.visit(url)
            }
            break;
        }
        true
    }
}
fn contains(r: RECT, x: i32, y: i32) -> bool {
    x >= r.left && x < r.right && y >= r.top && y < r.bottom
}
