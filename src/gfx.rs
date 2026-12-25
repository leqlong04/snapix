//! Lớp vẽ tối giản: Canvas (DIB 32bpp) + wrapper GDI+ phẳng.
use std::ptr::{null, null_mut};
use windows_sys::core::GUID;
use windows_sys::Win32::Foundation::RECT;
use windows_sys::Win32::Graphics::Gdi::*;
use windows_sys::Win32::Graphics::GdiPlus::*;

pub fn wide(s: &str) -> Vec<u16> {
    s.encode_utf16().chain(Some(0)).collect()
}

pub const PNG_CLSID: GUID = GUID::from_u128(0x557cf406_1a04_11d3_9a73_0000f81ef32e);

pub fn gdiplus_init() {
    unsafe {
        let mut token = 0usize;
        let mut input: GdiplusStartupInput = std::mem::zeroed();
        input.GdiplusVersion = 1;
        GdiplusStartup(&mut token, &input, null_mut());
    }
}

/// Lưu ảnh 0x00RRGGBB (từ trên xuống) ra PNG.
pub fn save_png(px: &[u32], w: i32, h: i32, path: *const u16) -> bool {
    unsafe {
        let mut bmp = null_mut();
        // 0x00022009 = PixelFormat32bppRGB
        if GdipCreateBitmapFromScan0(w, h, w * 4, 0x0002_2009, px.as_ptr() as _, &mut bmp) != 0 {
            return false;
        }
        let ok = GdipSaveImageToFile(bmp as _, path, &PNG_CLSID, null()) == 0;
        GdipDisposeImage(bmp as _);
        ok
    }
}

pub struct Canvas {
    pub dc: HDC,
    bmp: HBITMAP,
    old: HGDIOBJ,
    bits: *mut u32,
    pub w: i32,
    pub h: i32,
}

impl Canvas {
    pub fn new(w: i32, h: i32) -> Option<Canvas> {
        unsafe {
            let mut bi: BITMAPINFO = std::mem::zeroed();
            bi.bmiHeader.biSize = std::mem::size_of::<BITMAPINFOHEADER>() as u32;
            bi.bmiHeader.biWidth = w;
            bi.bmiHeader.biHeight = -h;
            bi.bmiHeader.biPlanes = 1;
            bi.bmiHeader.biBitCount = 32;
            let mut bits = null_mut();
            let bmp = CreateDIBSection(null_mut(), &bi, DIB_RGB_COLORS, &mut bits, null_mut(), 0);
            if bmp.is_null() || bits.is_null() {
                return None;
            }
            let dc = CreateCompatibleDC(null_mut());
            let old = SelectObject(dc, bmp);
            Some(Canvas { dc, bmp, old, bits: bits as _, w, h })
        }
    }

    pub fn pixels(&mut self) -> &mut [u32] {
        unsafe {
            GdiFlush();
            std::slice::from_raw_parts_mut(self.bits, (self.w * self.h) as usize)
        }
    }

    pub fn blit(&self, r: &RECT, src: &Canvas) {
        unsafe {
            BitBlt(self.dc, r.left, r.top, r.right - r.left, r.bottom - r.top, src.dc, r.left, r.top, SRCCOPY);
        }
    }

    /// Che mờ kiểu ô vuông: mỗi ô lấy màu trung bình.
    pub fn mosaic(&mut self, r: &RECT, block: i32) {
        let (w, h) = (self.w, self.h);
        let (l, t, rr, b) = (r.left.max(0), r.top.max(0), r.right.min(w), r.bottom.min(h));
        let px = self.pixels();
        let mut y = t;
        while y < b {
            let y2 = (y + block).min(b);
            let mut x = l;
            while x < rr {
                let x2 = (x + block).min(rr);
                let (mut sr, mut sg, mut sb) = (0u32, 0u32, 0u32);
                for yy in y..y2 {
                    for p in &px[(yy * w + x) as usize..(yy * w + x2) as usize] {
                        sr += p >> 16 & 255;
                        sg += p >> 8 & 255;
                        sb += p & 255;
                    }
                }
                let n = ((x2 - x) * (y2 - y)) as u32;
                let c = (sr / n) << 16 | (sg / n) << 8 | sb / n;
                for yy in y..y2 {
                    px[(yy * w + x) as usize..(yy * w + x2) as usize].fill(c);
                }
                x = x2;
            }
            y = y2;
        }
    }
}

impl Drop for Canvas {
    fn drop(&mut self) {
        unsafe {
            SelectObject(self.dc, self.old);
            DeleteObject(self.bmp);
            DeleteDC(self.dc);
        }
    }
}

pub struct Font {
    fam: *mut GpFontFamily,
    font: *mut GpFont,
}

impl Font {
    pub fn new(name: &str, px: f32, bold: bool) -> Font {
        unsafe {
            let (mut fam, mut font) = (null_mut(), null_mut());
            GdipCreateFontFamilyFromName(wide(name).as_ptr(), null_mut(), &mut fam);
            GdipCreateFont(fam, px, bold as i32, 2 /* pixel */, &mut font);
            Font { fam, font }
        }
    }
}

impl Drop for Font {
    fn drop(&mut self) {
        unsafe {
            GdipDeleteFont(self.font);
            GdipDeleteFontFamily(self.fam);
        }
    }
}

pub struct G(*mut GpGraphics);

impl G {
    pub fn new(c: &Canvas) -> G {
        unsafe {
            let mut g = null_mut();
            GdipCreateFromHDC(c.dc, &mut g);
            GdipSetSmoothingMode(g, 4 /* AntiAlias */);
            GdipSetTextRenderingHint(g, 3 /* AntiAliasGridFit */);
            G(g)
        }
    }

    pub fn clip(&self, r: &RECT) {
        unsafe {
            GdipSetClipRect(self.0, r.left as f32, r.top as f32, (r.right - r.left) as f32, (r.bottom - r.top) as f32, 0);
        }
    }

    fn pen(&self, color: u32, width: f32, dash: bool, f: impl FnOnce(*mut GpPen)) {
        unsafe {
            let mut p = null_mut();
            GdipCreatePen1(color, width, 2, &mut p);
            if dash {
                GdipSetPenDashStyle(p, 1);
            }
            f(p);
            GdipDeletePen(p);
        }
    }

    fn brush(&self, color: u32, f: impl FnOnce(*mut GpBrush)) {
        unsafe {
            let mut b = null_mut();
            GdipCreateSolidFill(color, &mut b);
            f(b as _);
            GdipDeleteBrush(b as _);
        }
    }

    pub fn lines(&self, color: u32, width: f32, pts: &[(f32, f32)], round: bool) {
        let p: Vec<PointF> = pts.iter().map(|p| PointF { X: p.0, Y: p.1 }).collect();
        self.pen(color, width, false, |pen| unsafe {
            let cap = if round { 2 } else { 0 };
            GdipSetPenStartCap(pen, cap);
            GdipSetPenEndCap(pen, cap);
            GdipSetPenLineJoin(pen, 2);
            GdipDrawLines(self.0, pen, p.as_ptr(), p.len() as i32);
        });
    }

    pub fn rect(&self, color: u32, width: f32, r: &RECT, dash: bool) {
        self.pen(color, width, dash, |p| unsafe {
            GdipDrawRectangle(self.0, p, r.left as f32, r.top as f32, (r.right - r.left) as f32, (r.bottom - r.top) as f32);
        });
    }

    pub fn ellipse(&self, color: u32, width: f32, r: &RECT) {
        self.pen(color, width, false, |p| unsafe {
            GdipDrawEllipse(self.0, p, r.left as f32, r.top as f32, (r.right - r.left) as f32, (r.bottom - r.top) as f32);
        });
    }

    pub fn fill(&self, color: u32, r: &RECT) {
        self.brush(color, |b| unsafe {
            // Lệch nửa pixel để mép không bị khử răng cưa thành viền mờ.
            GdipFillRectangle(self.0, b, r.left as f32 - 0.5, r.top as f32 - 0.5, (r.right - r.left) as f32, (r.bottom - r.top) as f32);
        });
    }

    pub fn disc(&self, color: u32, cx: f32, cy: f32, r: f32) {
        self.brush(color, |b| unsafe {
            GdipFillEllipse(self.0, b, cx - r, cy - r, r * 2.0, r * 2.0);
        });
    }

    pub fn polygon(&self, color: u32, pts: &[(f32, f32)]) {
        let p: Vec<PointF> = pts.iter().map(|p| PointF { X: p.0, Y: p.1 }).collect();
        self.brush(color, |b| unsafe {
            GdipFillPolygon(self.0, b, p.as_ptr(), p.len() as i32, 0);
        });
    }

    fn format(&self, center: bool, f: impl FnOnce(*mut GpStringFormat)) {
        unsafe {
            let mut s = null_mut();
            // MeasureTrailingSpaces | NoWrap | NoClip
            GdipCreateStringFormat(0x0800 | 0x1000 | 0x4000, 0, &mut s);
            if center {
                GdipSetStringFormatAlign(s, 1);
                GdipSetStringFormatLineAlign(s, 1);
            }
            f(s);
            GdipDeleteStringFormat(s);
        }
    }

    pub fn text(&self, color: u32, font: &Font, s: &[u16], x: f32, y: f32) {
        let r = RectF { X: x, Y: y, Width: 0.0, Height: 0.0 };
        self.format(false, |f| self.brush(color, |b| unsafe {
            GdipDrawString(self.0, s.as_ptr(), s.len() as i32, font.font, &r, f, b);
        }));
    }

    pub fn text_center(&self, color: u32, font: &Font, s: &str, r: &RECT) {
        let s: Vec<u16> = s.encode_utf16().collect();
        let r = RectF { X: r.left as f32, Y: r.top as f32, Width: (r.right - r.left) as f32, Height: (r.bottom - r.top) as f32 };
        self.format(true, |f| self.brush(color, |b| unsafe {
            GdipDrawString(self.0, s.as_ptr(), s.len() as i32, font.font, &r, f, b);
        }));
    }

    /// (rộng, cao, chiều cao một dòng)
    pub fn measure(&self, font: &Font, s: &[u16]) -> (f32, f32, f32) {
        unsafe {
            let r = RectF { X: 0.0, Y: 0.0, Width: 0.0, Height: 0.0 };
            let mut o = r;
            let mut lh = 0.0;
            GdipGetFontHeight(font.font, self.0, &mut lh);
            self.format(false, |f| {
                GdipMeasureString(self.0, s.as_ptr(), s.len() as i32, font.font, &r, f, &mut o, null_mut(), null_mut());
            });
            (o.Width, o.Height.max(lh), lh)
        }
    }
}

impl Drop for G {
    fn drop(&mut self) {
        unsafe {
            GdipDeleteGraphics(self.0);
        }
    }
}
