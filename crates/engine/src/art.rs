//! Small pictures made in memory: shapes with smooth edges and Windows's own text on them, for the tray icon and the cards.
use kairos_media::Image;
use kairos_win::wide;
use std::sync::Once;
use windows::Win32::Foundation::*;
use windows::Win32::Graphics::Gdi::*;
use windows::Win32::UI::WindowsAndMessaging::*;
use windows::core::PCWSTR;

pub const PLATE: u32 = 0x2E2726;
pub const ROSE: u32 = 0xF48BA4;
pub const GREEN: u32 = 0x2ED47A;
pub const AMBER: u32 = 0xFFB020;
pub const GREY: u32 = 0xA3928F;

/// Premultiplied BGRA, from the top.
pub struct Canvas { pub w: i32, pub h: i32, pub px: Vec<u8> }
impl Canvas {
    pub fn new(w: i32, h: i32) -> Canvas { Canvas { w, h, px: vec![0; (w * h * 4) as usize] } }
    fn mix(&mut self, x: i32, y: i32, rgb: u32, a: f32) {
        if a <= 0.0 || x < 0 || y < 0 || x >= self.w || y >= self.h { return; }
        let p = &mut self.px[((y * self.w + x) * 4) as usize..][..4];
        for (c, p) in p.iter_mut().enumerate() {
            let v = if c == 3 { 255.0 } else { (rgb >> (8 * c) & 255) as f32 };
            *p = (v * a + *p as f32 * (1.0 - a) + 0.5) as u8;
        }
    }
    /// Fills where `distance` (pixels to the edge, negative inside) says.
    pub fn fill(&mut self, rgb: u32, alpha: f32, distance: impl Fn(f32, f32) -> f32) {
        for y in 0..self.h { for x in 0..self.w { self.mix(x, y, rgb, (0.5 - distance(x as f32 + 0.5, y as f32 + 0.5)).clamp(0.0, 1.0) * alpha); } }
    }
    pub fn round_rect(&mut self, rgb: u32, alpha: f32, (x, y, w, h): (f32, f32, f32, f32), r: f32) { self.fill(rgb, alpha, move |px, py| rounded(px, py, x, y, w, h, r)); }
    pub fn round_frame(&mut self, rgb: u32, alpha: f32, (x, y, w, h): (f32, f32, f32, f32), r: f32, line: f32) { self.fill(rgb, alpha, move |px, py| (rounded(px, py, x, y, w, h, r) + line / 2.0).abs() - line / 2.0); }
    pub fn disc(&mut self, rgb: u32, cx: f32, cy: f32, r: f32) { self.fill(rgb, 1.0, move |x, y| (x - cx).hypot(y - cy) - r); }
    /// A line through the points with round ends.
    pub fn stroke(&mut self, rgb: u32, points: &[(f32, f32)], width: f32) {
        let points = points.to_vec();
        self.fill(rgb, 1.0, move |x, y| points.windows(2).map(|p| segment(x, y, p[0], p[1])).fold(f32::MAX, f32::min) - width / 2.0);
    }
    /// Kairos's broken ring: three arcs (degrees, clockwise from the right).
    pub fn ring(&mut self, rgb: u32, cx: f32, cy: f32, r: f32, width: f32) {
        const ARCS: [(f32, f32); 3] = [(354.5, 101.5), (118.5, 95.5), (236.5, 95.5)];
        self.fill(rgb, 1.0, move |x, y| {
            let (dx, dy) = (x - cx, y - cy);
            let a = dy.atan2(dx).to_degrees().rem_euclid(360.0);
            let far = dx.hypot(dy).max(0.01);
            let outside = ARCS.iter().map(|&(s, n)| { let k = (a - s).rem_euclid(360.0); if k <= n { 0.0 } else { (k - n).min(360.0 - k).to_radians() * far } }).fold(f32::MAX, f32::min);
            ((far - r).abs() - width / 2.0).max(outside)
        });
    }
    /// Lays a picture over this one, scaled into the box.
    pub fn picture(&mut self, i: &Image, (x, y, w, h): (f32, f32, f32, f32), alpha: f32) {
        if i.width == 0 || i.height == 0 || w < 1.0 || h < 1.0 { return; }
        let (kx, ky) = (i.width as f32 / w, i.height as f32 / h);
        for py in (y as i32).max(0)..((y + h).ceil() as i32).min(self.h) {
            for px in (x as i32).max(0)..((x + w).ceil() as i32).min(self.w) {
                let (u, v) = ((px as f32 + 0.5 - x) * kx, (py as f32 + 0.5 - y) * ky);
                if u < 0.0 || v < 0.0 || u >= i.width as f32 || v >= i.height as f32 { continue; }
                let s = area(i, u, v, kx.max(1.0), ky.max(1.0));
                let a = s[3] * alpha;
                let p = &mut self.px[((py * self.w + px) * 4) as usize..][..4];
                for c in 0..4 { p[c] = (s[c] * alpha + p[c] as f32 * (1.0 - a / 255.0) + 0.5).min(255.0) as u8; }
            }
        }
    }
    /// Lays another canvas over this one.
    pub fn over(&mut self, o: &Canvas, x: i32, y: i32) {
        for oy in 0..o.h {
            for ox in 0..o.w {
                let s = &o.px[((oy * o.w + ox) * 4) as usize..][..4];
                let (tx, ty) = (x + ox, y + oy);
                if s[3] == 0 || tx < 0 || ty < 0 || tx >= self.w || ty >= self.h { continue; }
                let p = &mut self.px[((ty * self.w + tx) * 4) as usize..][..4];
                for c in 0..4 { p[c] = (s[c] as u32 + p[c] as u32 * (255 - s[3] as u32) / 255).min(255) as u8; }
            }
        }
    }
    /// Keeps only what is inside a rounded box.
    pub fn clip(&mut self, (x, y, w, h): (f32, f32, f32, f32), r: f32) {
        for py in 0..self.h { for px in 0..self.w {
            let k = (0.5 - rounded(px as f32 + 0.5, py as f32 + 0.5, x, y, w, h, r)).clamp(0.0, 1.0);
            if k < 1.0 { for p in &mut self.px[((py * self.w + px) * 4) as usize..][..4] { *p = (*p as f32 * k) as u8; } }
        } }
    }
    pub fn text(&mut self, f: &Font, words: &str, rgb: u32, at: RECT, style: DRAW_TEXT_FORMAT) {
        let (w, h) = (at.right - at.left, at.bottom - at.top);
        if w <= 0 || h <= 0 || words.is_empty() { return; }
        let Some(d) = Dib::new(w, h) else { return };
        unsafe {
            SelectObject(d.dc, f.0.into());
            SetBkMode(d.dc, TRANSPARENT);
            SetTextColor(d.dc, COLORREF(0xFFFFFF));
            let mut t: Vec<u16> = words.encode_utf16().collect();
            DrawTextW(d.dc, &mut t, &mut RECT { left: 0, top: 0, right: w, bottom: h }, style | DT_NOPREFIX);
            let _ = GdiFlush();
        }
        for (i, p) in d.pixels().chunks_exact(4).enumerate() { self.mix(at.left + i as i32 % w, at.top + i as i32 / w, rgb, p[1] as f32 / 255.0); }
    }
    /// An icon of it; the caller destroys it.
    pub fn icon(&self) -> Option<HICON> {
        let d = Dib::new(self.w, self.h)?;
        d.pixels().copy_from_slice(&self.px);
        unsafe {
            let mask = CreateBitmap(self.w, self.h, 1, 1, None);
            let i = CreateIconIndirect(&ICONINFO { fIcon: true.into(), hbmMask: mask, hbmColor: d.bitmap, ..Default::default() }).ok();
            let _ = DeleteObject(mask.into());
            i
        }
    }
}
fn rounded(px: f32, py: f32, x: f32, y: f32, w: f32, h: f32, r: f32) -> f32 {
    let (qx, qy) = ((px - x - w / 2.0).abs() - w / 2.0 + r, (py - y - h / 2.0).abs() - h / 2.0 + r);
    qx.max(0.0).hypot(qy.max(0.0)) + qx.max(qy).min(0.0) - r
}
fn segment(x: f32, y: f32, a: (f32, f32), b: (f32, f32)) -> f32 {
    let (dx, dy) = (b.0 - a.0, b.1 - a.1);
    let k = (((x - a.0) * dx + (y - a.1) * dy) / (dx * dx + dy * dy).max(1e-6)).clamp(0.0, 1.0);
    (x - a.0 - k * dx).hypot(y - a.1 - k * dy)
}
/// The mean of the pixels under one of the output's.
fn area(i: &Image, u: f32, v: f32, kx: f32, ky: f32) -> [f32; 4] {
    let (w, h) = (i.width as i32, i.height as i32);
    let (x0, x1) = ((u - kx / 2.0).floor() as i32, (u + kx / 2.0).ceil() as i32);
    let (y0, y1) = ((v - ky / 2.0).floor() as i32, (v + ky / 2.0).ceil() as i32);
    let (mut sum, mut all) = ([0f32; 4], 0f32);
    for y in y0..y1 {
        let wy = ((y + 1) as f32).min(v + ky / 2.0) - (y as f32).max(v - ky / 2.0);
        for x in x0..x1 {
            let k = wy * (((x + 1) as f32).min(u + kx / 2.0) - (x as f32).max(u - kx / 2.0));
            if k <= 0.0 { continue; }
            let o = ((y.clamp(0, h - 1) * w + x.clamp(0, w - 1)) * 4) as usize;
            for c in 0..4 { sum[c] += i.pixels[o + c] as f32 * k; }
            all += k;
        }
    }
    sum.map(|s| s / all.max(1e-6))
}

/// A picture Windows can draw on and show.
pub struct Dib { pub dc: HDC, pub bitmap: HBITMAP, old: HGDIOBJ, bits: *mut u8, size: usize }
impl Dib {
    pub fn new(w: i32, h: i32) -> Option<Dib> {
        unsafe {
            let dc = CreateCompatibleDC(None);
            let info = BITMAPINFO { bmiHeader: BITMAPINFOHEADER { biSize: size_of::<BITMAPINFOHEADER>() as u32, biWidth: w, biHeight: -h, biPlanes: 1, biBitCount: 32, ..Default::default() }, ..Default::default() };
            let mut bits = std::ptr::null_mut();
            match CreateDIBSection(Some(dc), &info, DIB_RGB_COLORS, &mut bits, None, 0) {
                Ok(bitmap) if !bits.is_null() => { let old = SelectObject(dc, bitmap.into()); Some(Dib { dc, bitmap, old, bits: bits as _, size: (w * h * 4) as usize }) }
                _ => { let _ = DeleteDC(dc); None }
            }
        }
    }
    #[allow(clippy::mut_from_ref)]
    pub fn pixels(&self) -> &mut [u8] { unsafe { std::slice::from_raw_parts_mut(self.bits, self.size) } }
}
impl Drop for Dib { fn drop(&mut self) { unsafe { SelectObject(self.dc, self.old); let _ = DeleteObject(self.bitmap.into()); let _ = DeleteDC(self.dc); } } }

pub struct Font(pub HFONT);
impl Drop for Font { fn drop(&mut self) { unsafe { let _ = DeleteObject(self.0.into()); } } }
impl Font {
    /// Kairos's own letters: Plex for Arabic, Inter for the rest, Windows's for Chinese. `px`: the letters' height.
    pub fn new(words: &str, px: f32, strong: bool) -> Font {
        static ONCE: Once = Once::new();
        ONCE.call_once(|| for f in ["IBMPlexSansArabic-Regular", "IBMPlexSansArabic-SemiBold", "Inter-Regular", "Inter-SemiBold"] { load_font(&kairos_core::paths::asset(&format!("uifonts/{f}.ttf"))); });
        let any = |lo: char, hi: char| words.chars().any(|c| (lo..=hi).contains(&c));
        let family = if any('\u{0600}', '\u{06FF}') { "IBM Plex Sans Arabic" } else if any('\u{2E80}', '\u{9FFF}') { "Microsoft YaHei UI" } else { "Inter" };
        let ours = family != "Microsoft YaHei UI";
        Font::of(&if strong && ours { format!("{family} SemiBold") } else { family.into() }, px, if strong && !ours { 700 } else { 400 })
    }
    pub fn of(family: &str, px: f32, weight: i32) -> Font {
        Font(unsafe { CreateFontW(-(px.round() as i32), 0, 0, 0, weight, 0, 0, 0, DEFAULT_CHARSET, OUT_TT_PRECIS, CLIP_DEFAULT_PRECIS, ANTIALIASED_QUALITY, FF_DONTCARE.0 as u32, PCWSTR(wide(family).as_ptr())) })
    }
    /// Width and height of the words, broken at `width` when it is given.
    pub fn measure(&self, words: &str, width: Option<i32>) -> (i32, i32) {
        if words.is_empty() { return (0, 0); }
        unsafe {
            let dc = CreateCompatibleDC(None);
            let old = SelectObject(dc, self.0.into());
            let mut t: Vec<u16> = words.encode_utf16().collect();
            let mut r = RECT { right: width.unwrap_or(i32::MAX / 4), ..Default::default() };
            DrawTextW(dc, &mut t, &mut r, DT_CALCRECT | DT_NOPREFIX | if width.is_some() { DT_WORDBREAK } else { DT_SINGLELINE });
            SelectObject(dc, old);
            let _ = DeleteDC(dc);
            (r.right, r.bottom)
        }
    }
}
/// A font file for this process only.
pub fn load_font(file: &std::path::Path) -> bool { unsafe { AddFontResourceExW(PCWSTR(wide(file).as_ptr()), FR_PRIVATE, None) > 0 } }

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn shapes_cover_what_they_should() {
        let mut c = Canvas::new(20, 20);
        c.round_rect(0xFF0000, 1.0, (0.0, 0.0, 20.0, 20.0), 6.0);
        let at = |c: &Canvas, x: usize, y: usize| c.px[(y * 20 + x) * 4..][..4].to_vec();
        assert_eq!(at(&c, 10, 10), [0, 0, 255, 255]);
        assert_eq!(at(&c, 0, 0)[3], 0);
        c.disc(0x00FF00, 10.0, 10.0, 3.0);
        assert_eq!(at(&c, 10, 10), [0, 255, 0, 255]);
        c.picture(&Image { width: 2, height: 1, pixels: vec![255, 255, 255, 255, 0, 0, 0, 0] }, (0.0, 0.0, 20.0, 20.0), 1.0);
        assert_eq!(at(&c, 3, 10), [255; 4]);
        assert_eq!(at(&c, 16, 10), [0, 0, 255, 255]);
    }
    #[test]
    fn words_leave_ink() {
        let mut c = Canvas::new(120, 30);
        let f = Font::new("تم الحفظ", 18.0, true);
        assert!(f.measure("تم الحفظ", None).0 > 10);
        c.text(&f, "تم الحفظ", 0xFFFFFF, RECT { left: 0, top: 0, right: 120, bottom: 30 }, DT_SINGLELINE | DT_RTLREADING | DT_RIGHT);
        assert!(c.px.iter().any(|&p| p > 100));
        assert!(c.icon().is_some_and(|i| unsafe { DestroyIcon(i) }.is_ok()));
    }
}
