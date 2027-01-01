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
        let families = [
            if display {
                "Segoe UI Variable Display"
            } else {
                "Segoe UI Variable Text"
            },
            "Segoe UI Variable",
            "Segoe UI",
        ];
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
            if flags & ICON != 0 {
                ANTIALIASED_QUALITY
            } else {
                CLEARTYPE_QUALITY
            } as _,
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

// The start page and taskbar share the same multi-resolution icon resource.
// Own one appropriately sized frame for the lifetime of the start page.
use windows_sys::Win32::UI::WindowsAndMessaging::{
    DI_NORMAL, DestroyIcon, DrawIconEx, HICON, IMAGE_ICON, LoadImageW,
};
pub(super) struct BrandIcon(HICON);
impl BrandIcon {
    pub(super) fn load() -> Self {
        unsafe {
            let size = windows_sys::Win32::UI::HiDpi::GetDpiForSystem() as i32 * 64 / 96;
            Self::sized(size)
        }
    }
    fn sized(size: i32) -> Self {
        unsafe {
            let module =
                windows_sys::Win32::System::LibraryLoader::GetModuleHandleW(std::ptr::null());
            Self(LoadImageW(
                module,
                std::ptr::without_provenance(1),
                IMAGE_ICON,
                size,
                size,
                0,
            ))
        }
    }
}
/// Keep the two handles alive until the window is destroyed. Windows uses
/// different images for Alt+Tab, the caption, and the taskbar.
pub(super) fn window_icons(hwnd: HWND) -> [BrandIcon; 2] {
    use windows_sys::Win32::UI::WindowsAndMessaging::*;
    [(ICON_SMALL, SM_CXSMICON), (ICON_BIG, SM_CXICON)].map(|(kind, metric)| unsafe {
        let image = BrandIcon::sized(GetSystemMetrics(metric));
        if !image.0.is_null() {
            SendMessageW(hwnd, WM_SETICON, kind as usize, image.0 as isize);
        }
        image
    })
}
impl Drop for BrandIcon {
    fn drop(&mut self) {
        if !self.0.is_null() {
            unsafe {
                DestroyIcon(self.0);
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
    pub(super) fn from_dc(dc: HDC, fonts: &'a mut Fonts) -> Self {
        Self {
            dc,
            fonts,
            scale: 100,
        }
    }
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
    // Rasterize only small UI paths, never a window-sized supersampling buffer.
    // A top-down DIB accepts premultiplied BGRA directly (red/blue swapped below).
    fn path(&self, r: RECT, color: u32, b: tiny_skia::PathBuilder) -> bool {
        use tiny_skia::*;
        let (w, h) = (r.right - r.left, r.bottom - r.top);
        if w <= 0 || h <= 0 || w.saturating_mul(h) > 98304 {
            return false;
        }
        let Some(path) = b.finish() else { return false };
        let info = BITMAPINFO {
            bmiHeader: BITMAPINFOHEADER {
                biSize: size_of::<BITMAPINFOHEADER>() as u32,
                biWidth: w,
                biHeight: -h,
                biPlanes: 1,
                biBitCount: 32,
                ..Default::default()
            },
            ..Default::default()
        };
        unsafe {
            if RectVisible(self.dc, &r) == 0 {
                return true;
            }
            let mut pixels = std::ptr::null_mut();
            let bm = CreateDIBSection(self.dc, &info, DIB_RGB_COLORS, &mut pixels, null_mut(), 0);
            if bm.is_null() {
                return false;
            }
            let dc = CreateCompatibleDC(self.dc);
            let ok = if !dc.is_null() && !pixels.is_null() {
                let data =
                    std::slice::from_raw_parts_mut(pixels.cast::<u8>(), (4 * w * h) as usize);
                data.fill(0);
                let mut surface = PixmapMut::from_bytes(data, w as u32, h as u32).unwrap();
                let mut paint = Paint::default();
                paint.set_color_rgba8(color as u8, (color >> 8) as u8, (color >> 16) as u8, 255);
                surface.fill_path(
                    &path,
                    &paint,
                    FillRule::Winding,
                    Transform::identity(),
                    None,
                );
                let prev = SelectObject(dc, bm);
                let result = GdiAlphaBlend(
                    self.dc,
                    r.left,
                    r.top,
                    w,
                    h,
                    dc,
                    0,
                    0,
                    w,
                    h,
                    BLENDFUNCTION {
                        BlendOp: AC_SRC_OVER as u8,
                        BlendFlags: 0,
                        SourceConstantAlpha: 255,
                        AlphaFormat: AC_SRC_ALPHA as u8,
                    },
                );
                SelectObject(dc, prev);
                result != 0
            } else {
                false
            };
            DeleteDC(dc);
            DeleteObject(bm);
            ok
        }
    }
    fn smooth_rect(&self, r: RECT, rad: i32, color: u32) -> bool {
        let (w, h) = ((r.right - r.left) as f32, (r.bottom - r.top) as f32);
        if w <= 0. || h <= 0. || w * h > 98304. {
            return false;
        }
        let d = (rad as f32).min(w.min(h) * 0.5);
        let k = d * 0.44771525;
        let mut b = tiny_skia::PathBuilder::new();
        b.move_to(d, 0.);
        b.line_to(w - d, 0.);
        b.cubic_to(w - k, 0., w, k, w, d);
        b.line_to(w, h - d);
        b.cubic_to(w, h - k, w - k, h, w - d, h);
        b.line_to(d, h);
        b.cubic_to(k, h, 0., h - k, 0., h - d);
        b.line_to(0., d);
        b.cubic_to(0., k, k, 0., d, 0.);
        b.close();
        self.path(r, color, b)
    }
    pub fn rounded(&self, r: RECT, rad: i32, color: u32) {
        unsafe {
            SetDCBrushColor(self.dc, rgb(color));
            if rad == 0 {
                FillRect(self.dc, &r, GetStockObject(DC_BRUSH));
            } else if !self.smooth_rect(r, rad, color) {
                RoundRect(self.dc, r.left, r.top, r.right, r.bottom, 2 * rad, 2 * rad);
            }
        }
    }
    pub fn fill(&self, r: RECT, color: u32) {
        self.rounded(r, 0, color)
    }
    pub fn poly(&self, coords: &[(i32, i32)], color: u32) {
        if let Some(&(x, y)) = coords.first() {
            let mut r = rect(x, y, 0, 0);
            for &(x, y) in coords {
                r.left = r.left.min(x);
                r.top = r.top.min(y);
                r.right = r.right.max(x);
                r.bottom = r.bottom.max(y);
            }
            let mut path = tiny_skia::PathBuilder::new();
            path.move_to((x - r.left) as f32, (y - r.top) as f32);
            for &(x, y) in &coords[1..] {
                path.line_to((x - r.left) as f32, (y - r.top) as f32)
            }
            path.close();
            if self.path(r, color, path) {
                return;
            }
        }
        let points: Vec<POINT> = coords.iter().map(|&(x, y)| POINT { x, y }).collect();
        unsafe {
            SetDCBrushColor(self.dc, rgb(color));
            Polygon(self.dc, points.as_ptr(), points.len() as i32);
        }
    }
    pub(super) fn brand_icon(&self, icon: &BrandIcon, x: i32, y: i32, size: i32) {
        unsafe {
            DrawIconEx(self.dc, x, y, icon.0, size, size, 0, null_mut(), DI_NORMAL);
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

// The two bundled favicons are decoded locally. Both DuckDuckGo variants
// advertise the same favicon. The full provider name stays in the UI.
pub(super) struct ProviderImage(HBITMAP);
impl Drop for ProviderImage {
    fn drop(&mut self) {
        unsafe {
            DeleteObject(self.0);
        }
    }
}
impl ProviderImage {
    pub(super) fn bitmap(&self) -> HBITMAP {
        self.0
    }
    pub(super) fn new(provider: crate::net::Provider, size: i32) -> Option<Self> {
        use tiny_skia::{FilterQuality, Pixmap, PixmapPaint, Transform};
        if !(1..=128).contains(&size) {
            return None;
        }
        let png: &[u8] = match provider {
            crate::net::Provider::Google => include_bytes!("../../assets/google.png"),
            _ => include_bytes!("../../assets/duckduckgo.png"),
        };
        let src = Pixmap::decode_png(png).ok()?;
        // Integrate 3×3 samples per pixel for small logos. A single point
        // sample drops fine strokes on the bill and the white border.
        let n = size as usize;
        let side = (n * 3) as u32;
        let mut dst = Pixmap::new(side, side)?;
        let scale = side as f32 / src.width() as f32;
        dst.draw_pixmap(
            0,
            0,
            src.as_ref(),
            &PixmapPaint {
                quality: FilterQuality::Bicubic,
                ..Default::default()
            },
            Transform::from_scale(scale, scale),
            None,
        );
        let info = BITMAPINFO {
            bmiHeader: BITMAPINFOHEADER {
                biSize: size_of::<BITMAPINFOHEADER>() as _,
                biWidth: size,
                biHeight: -size,
                biPlanes: 1,
                biBitCount: 32,
                ..Default::default()
            },
            ..Default::default()
        };
        unsafe {
            let mut bits = null_mut();
            let bitmap =
                CreateDIBSection(null_mut(), &info, DIB_RGB_COLORS, &mut bits, null_mut(), 0);
            if bitmap.is_null() {
                return None;
            }
            let image = Self(bitmap);
            if bits.is_null() {
                return None;
            }
            let pixels = std::slice::from_raw_parts_mut(bits.cast::<[u8; 4]>(), n * n);
            for (i, target) in pixels.iter_mut().enumerate() {
                let start = (i / n * 3 * side as usize) + (i % n) * 3;
                let mut sum = [4u16; 4];
                for row in 0..3 {
                    let offset = start + row * side as usize;
                    for pixel in &dst.pixels()[offset..offset + 3] {
                        sum[0] += pixel.blue() as u16;
                        sum[1] += pixel.green() as u16;
                        sum[2] += pixel.red() as u16;
                        sum[3] += pixel.alpha() as u16;
                    }
                }
                *target = sum.map(|v| (v / 9) as u8);
            }
            Some(image)
        }
    }
}
impl Canvas<'_> {
    pub(super) fn provider(&self, p: crate::net::Provider, x: i32, y: i32, size: i32) {
        // System-DPI-aware process: at most two small rasters per provider.
        thread_local! {static LOGOS: std::cell::RefCell<Vec<(bool,i32,ProviderImage)>>=const{std::cell::RefCell::new(Vec::new())};}
        LOGOS.with_borrow_mut(|cache| unsafe {
            let google = p == crate::net::Provider::Google;
            let bitmap = if let Some((_, _, image)) =
                cache.iter().find(|(g, s, _)| *g == google && *s == size)
            {
                image.bitmap()
            } else {
                let Some(image) = ProviderImage::new(p, size) else {
                    return;
                };
                let bitmap = image.bitmap();
                cache.push((google, size, image));
                bitmap
            };
            let dc = CreateCompatibleDC(self.dc);
            if !dc.is_null() {
                let old = SelectObject(dc, bitmap);
                GdiAlphaBlend(
                    self.dc,
                    x,
                    y,
                    size,
                    size,
                    dc,
                    0,
                    0,
                    size,
                    size,
                    BLENDFUNCTION {
                        BlendOp: AC_SRC_OVER as _,
                        BlendFlags: 0,
                        SourceConstantAlpha: 255,
                        AlphaFormat: AC_SRC_ALPHA as _,
                    },
                );
                SelectObject(dc, old);
                DeleteDC(dc);
            }
        });
    }
}
