//! Small GDI adapter. Fonts are shared across frames, bitmaps exist only during paint.
use crate::{
    engine::{self, Font, layout::Metrics},
    wide,
};
use std::ptr::null_mut;
use windows_sys::{
    Win32::{Foundation::*, Graphics::Gdi::*},
    core::w,
};
pub const ICON: u8 = 16;
pub const MEDIUM: u8 = 32;
pub const WHITE: u32 = 0xffffff;
pub const ACCENT: u32 = 0x226ec9;
pub const MUTED: u32 = 0x58616c;
pub fn rgb(c: u32) -> u32 {
    (c >> 16) | c & 0x00ff00 | (c & 255) << 16
}
pub fn rect(x: i32, y: i32, w: i32, h: i32) -> RECT {
    RECT {
        left: x,
        top: y,
        right: x + w,
        bottom: y + h,
    }
}
pub fn inside(r: RECT, x: i32, y: i32) -> bool {
    x >= r.left && x < r.right && y >= r.top && y < r.bottom
}
// Use an installed typeface only; never download fonts for a page.
fn system_face(display: bool) -> *const u16 {
    use std::sync::OnceLock;
    static TEXT: OnceLock<Vec<u16>> = OnceLock::new();
    static DISPLAY: OnceLock<Vec<u16>> = OnceLock::new();
    unsafe extern "system" fn found(
        _: *const LOGFONTW,
        _: *const TEXTMETRICW,
        _: u32,
        param: LPARAM,
    ) -> i32 {
        // EnumFontFamiliesExW calls us synchronously with our local flag.
        unsafe { *(param as *mut bool) = true };
        0
    }
    let slot = if display { &DISPLAY } else { &TEXT };
    slot.get_or_init(|| {
        let families = if display {
            [
                "SF Pro Display",
                "SF Pro",
                "SF Pro Text",
                "Inter",
                "Segoe UI Variable Display",
            ]
        } else {
            [
                "SF Pro Text",
                "SF Pro",
                "SF Pro Display",
                "Inter",
                "Segoe UI Variable Text",
            ]
        };
        unsafe {
            let dc = GetDC(null_mut());
            let family = families.into_iter().find(|name| {
                let mut desc = LOGFONTW {
                    lfCharSet: DEFAULT_CHARSET,
                    ..Default::default()
                };
                let chars = wide(name);
                desc.lfFaceName[..chars.len()].copy_from_slice(&chars);
                let mut present = false;
                EnumFontFamiliesExW(
                    dc,
                    &desc,
                    Some(found),
                    (&mut present as *mut bool) as isize,
                    0,
                );
                present
            });
            ReleaseDC(null_mut(), dc);
            wide(family.unwrap_or("Segoe UI"))
        }
    })
    .as_ptr()
}
fn face(px: i32, flags: u8) -> HFONT {
    let family = if flags & engine::SERIF != 0 && flags & engine::MONO == 0 {
        w!("Georgia")
    } else if flags & ICON != 0 {
        w!("Segoe Fluent Icons")
    } else if flags & engine::MONO != 0 {
        w!("Consolas")
    } else if flags & engine::SANS != 0 {
        w!("Arial")
    } else {
        system_face(px >= 25)
    };
    let weight = if flags & engine::BOLD != 0 {
        700
    } else if flags & MEDIUM != 0 {
        600
    } else {
        400
    };
    unsafe {
        CreateFontW(
            -px,
            0,
            0,
            0,
            weight,
            (flags & engine::ITALIC != 0) as u32,
            (flags & engine::UNDER != 0) as u32,
            0,
            DEFAULT_CHARSET as _,
            0,
            0,
            CLEARTYPE_QUALITY as _,
            0,
            family,
        )
    }
}
#[derive(Default)]
pub struct Fonts(Vec<(i32, u8, HFONT)>);
impl Fonts {
    pub fn get(&mut self, size: i32, flags: u8) -> HFONT {
        if let Some(f) = self.0.iter().rev().find(|f| f.0 == size && f.1 == flags) {
            return f.2;
        }
        if self.0.len() >= 96 {
            return self.0[0].2;
        }
        let f = face(size, flags);
        self.0.push((size, flags, f));
        f
    }
}
impl Drop for Fonts {
    fn drop(&mut self) {
        for f in &self.0 {
            unsafe {
                DeleteObject(f.2);
            }
        }
    }
}

pub struct Canvas<'a> {
    dc: HDC,
    pub fonts: &'a mut Fonts,
    pub scale: i32,
}
impl<'a> Canvas<'a> {
    pub fn measure<R>(
        hwnd: HWND,
        fonts: &'a mut Fonts,
        scale: i32,
        run: impl FnOnce(&mut Self) -> R,
    ) -> R {
        unsafe {
            let dc = GetDC(hwnd);
            let saved = SaveDC(dc);
            let out = run(&mut Self { dc, fonts, scale });
            RestoreDC(dc, saved);
            ReleaseDC(hwnd, dc);
            out
        }
    }
    pub fn paint(hwnd: HWND, fonts: &'a mut Fonts, scale: i32, run: impl FnOnce(&mut Self, RECT)) {
        unsafe {
            let mut info = PAINTSTRUCT::default();
            let target = BeginPaint(hwnd, &mut info);
            let r = info.rcPaint;
            let (w, h) = (r.right - r.left, r.bottom - r.top);
            if w > 0 && h > 0 {
                let buffer = CreateCompatibleDC(target);
                let bitmap = CreateCompatibleBitmap(target, w, h);
                let buffered = !buffer.is_null() && !bitmap.is_null();
                let dc = if buffered { buffer } else { target };
                let saved = SaveDC(dc);
                if buffered {
                    SelectObject(dc, bitmap);
                    SetViewportOrgEx(dc, -r.left, -r.top, null_mut());
                }
                SetBkMode(dc, TRANSPARENT as _);
                SelectObject(dc, GetStockObject(DC_BRUSH));
                SelectObject(dc, GetStockObject(NULL_PEN));
                run(&mut Self { dc, fonts, scale }, r);
                if buffered {
                    BitBlt(target, r.left, r.top, w, h, dc, r.left, r.top, SRCCOPY);
                }
                RestoreDC(dc, saved);
                DeleteDC(buffer);
                DeleteObject(bitmap);
            }
            EndPaint(hwnd, &info);
        }
    }
    pub fn clip(&self, r: RECT) {
        unsafe {
            IntersectClipRect(self.dc, r.left, r.top, r.right, r.bottom);
        }
    }
    pub fn masked(&self, r: RECT, radius: i32, paint: impl FnOnce()) {
        unsafe {
            let state = SaveDC(self.dc);
            if state == 0 {
                return paint();
            }
            // ExtSelectClipRgn consumes device coordinates. Partial repaints
            // translate the buffer origin to -rcPaint; map the mask as well.
            let mut origin = POINT::default();
            GetViewportOrgEx(self.dc, &mut origin);
            let region = CreateRoundRectRgn(
                r.left + origin.x,
                r.top + origin.y,
                r.right + origin.x + 1,
                r.bottom + origin.y + 1,
                radius * 2,
                radius * 2,
            );
            if !region.is_null() {
                ExtSelectClipRgn(self.dc, region, RGN_AND);
                DeleteObject(region);
            }
            paint();
            RestoreDC(self.dc, state);
        }
    }
    pub fn rounded(&self, r: RECT, rad: i32, color: u32) {
        unsafe {
            SetDCBrushColor(self.dc, rgb(color));
            if rad == 0 {
                FillRect(self.dc, &r, GetStockObject(DC_BRUSH));
            } else {
                RoundRect(self.dc, r.left, r.top, r.right, r.bottom, 2 * rad, 2 * rad);
            }
        }
    }
    pub fn fill(&self, r: RECT, color: u32) {
        self.rounded(r, 0, color)
    }
    pub fn poly(&self, coords: &[(i32, i32)], color: u32) {
        let points: Vec<POINT> = coords.iter().map(|&(x, y)| POINT { x, y }).collect();
        unsafe {
            SetDCBrushColor(self.dc, rgb(color));
            Polygon(self.dc, points.as_ptr(), points.len() as i32);
        }
    }
    pub fn point_font(&mut self, font: Font) {
        let f = self
            .fonts
            .get((i32::from(font.px) * self.scale + 50) / 100, font.flags);
        unsafe {
            SelectObject(self.dc, f);
        }
    }
    pub fn text(&mut self, r: RECT, text: &str, size: i32, flags: u8, color: u32) {
        let buf = wide(text);
        let mut area = r;
        unsafe {
            SelectObject(self.dc, self.fonts.get(size, flags));
            SetTextColor(self.dc, rgb(color));
            DrawTextW(
                self.dc,
                buf.as_ptr(),
                -1,
                &mut area,
                DT_CENTER | DT_VCENTER | DT_SINGLELINE | DT_NOPREFIX | DT_END_ELLIPSIS,
            );
        }
    }
    pub fn icon(&mut self, r: RECT, glyph: &str, size: i32, color: u32) {
        self.text(r, glyph, size, ICON, color)
    }
    pub fn run(&mut self, r: RECT, text: &[u16], style: engine::Style) {
        self.point_font(style.font);
        let mut area = r;
        area.right += 6;
        unsafe {
            SetTextColor(self.dc, rgb(style.fg));
            DrawTextW(
                self.dc,
                text.as_ptr(),
                text.len() as i32,
                &mut area,
                DT_SINGLELINE | DT_VCENTER | DT_NOPREFIX | DT_NOCLIP,
            );
        }
    }
}
impl Metrics for Canvas<'_> {
    fn fit(&mut self, font: Font, text: &[u16], pixels: i32) -> usize {
        self.point_font(font);
        let mut n = 0;
        unsafe {
            GetTextExtentExPointW(
                self.dc,
                text.as_ptr(),
                text.len() as i32,
                pixels,
                &mut n,
                null_mut(),
                &mut SIZE::default(),
            );
        }
        n.max(0) as usize
    }
    fn width(&mut self, font: Font, text: &[u16]) -> i32 {
        self.point_font(font);
        let mut size = SIZE::default();
        unsafe {
            GetTextExtentPoint32W(self.dc, text.as_ptr(), text.len() as i32, &mut size);
        }
        size.cx
    }
}
impl Canvas<'_> {
    pub fn image(&self, r: RECT, w: i32, h: i32, pixels: &[u32]) {
        debug_assert_eq!(pixels.len(), (w * h) as usize);
        let bmi = BITMAPINFO {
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
        unsafe {
            if w == r.right - r.left && h == r.bottom - r.top {
                SetDIBitsToDevice(
                    self.dc,
                    r.left,
                    r.top,
                    w as u32,
                    h as u32,
                    0,
                    0,
                    0,
                    h as u32,
                    pixels.as_ptr().cast(),
                    &bmi,
                    DIB_RGB_COLORS,
                );
            } else {
                SetStretchBltMode(self.dc, HALFTONE);
                SetBrushOrgEx(self.dc, 0, 0, std::ptr::null_mut());
                StretchDIBits(
                    self.dc,
                    r.left,
                    r.top,
                    r.right - r.left,
                    r.bottom - r.top,
                    0,
                    0,
                    w,
                    h,
                    pixels.as_ptr().cast(),
                    &bmi,
                    DIB_RGB_COLORS,
                    SRCCOPY,
                );
            }
        }
    }
    pub fn subtitle(&mut self, mut r: RECT, text: &str, size: i32) {
        let buf = wide(text);
        unsafe {
            SelectObject(self.dc, self.fonts.get(size, MEDIUM));
            SetTextColor(self.dc, rgb(WHITE));
            DrawTextW(
                self.dc,
                buf.as_ptr(),
                -1,
                &mut r,
                DT_CENTER | DT_WORDBREAK | DT_NOPREFIX | DT_END_ELLIPSIS,
            );
        }
    }
    pub fn wrap(&mut self, mut r: RECT, text: &str, size: i32, color: u32) {
        let buf = wide(text);
        unsafe {
            SelectObject(self.dc, self.fonts.get(size, MEDIUM));
            SetTextColor(self.dc, rgb(color));
            DrawTextW(
                self.dc,
                buf.as_ptr(),
                -1,
                &mut r,
                DT_LEFT | DT_WORDBREAK | DT_NOPREFIX | DT_END_ELLIPSIS,
            );
        }
    }
    pub fn left(&mut self, mut r: RECT, text: &str, size: i32, flags: u8, color: u32) {
        let buf = wide(text);
        unsafe {
            SelectObject(self.dc, self.fonts.get(size, flags));
            SetTextColor(self.dc, rgb(color));
            DrawTextW(
                self.dc,
                buf.as_ptr(),
                -1,
                &mut r,
                DT_LEFT | DT_VCENTER | DT_SINGLELINE | DT_NOPREFIX | DT_END_ELLIPSIS,
            );
        }
    }
}
pub fn mix(a: u32, b: u32, f: f32) -> u32 {
    let t = (f.clamp(0., 1.) * 256.) as u32;
    let m = 0xff00ff;
    ((((a & m) * (256 - t) + (b & m) * t) >> 8) & m)
        | ((((a & 0xff00) * (256 - t) + (b & 0xff00) * t) >> 8) & 0xff00)
}
pub fn inset(mut r: RECT, k: i32) -> RECT {
    r.left += k;
    r.right -= k;
    r.top += k;
    r.bottom -= k;
    r
}
pub fn offset(mut r: RECT, y: i32) -> RECT {
    r.top += y;
    r.bottom += y;
    r
}
pub fn intersects(a: RECT, b: RECT) -> bool {
    a.left < b.right && b.left < a.right && a.top < b.bottom && b.top < a.bottom
}
