//! Trạng thái vùng chọn + chú thích. Không phụ thuộc cửa sổ nên test được độc lập.
use crate::gfx::*;
use windows_sys::Win32::Foundation::RECT;
use windows_sys::Win32::Graphics::Gdi::{BitBlt, SRCCOPY};
use windows_sys::Win32::UI::WindowsAndMessaging::*;

#[derive(Clone, Copy, PartialEq)]
pub enum Tool { Move, Pen, Line, Arrow, Rect, Ellipse, Marker, Text, Number, Mosaic }
use Tool::*;

const TOOLS: [Tool; 10] = [Move, Pen, Line, Arrow, Rect, Ellipse, Marker, Text, Number, Mosaic];
pub const B_UNDO: usize = 10;
pub const B_REDO: usize = 11;
pub const B_COPY: usize = 12;
pub const B_SAVE: usize = 13;
pub const B_CLOSE: usize = 14;
const B_COLOR: usize = 15;
const B_SIZE: usize = 22;
const B_END: usize = 25;

const COLORS: [u32; 7] = [0xFFE53935, 0xFFFB8C00, 0xFFFDD835, 0xFF43A047, 0xFF1E88E5, 0xFF212121, 0xFFFFFFFF];
const TIPS: [&str; 15] = [
    "Di chuyển vùng chọn hoặc chú thích", "Bút vẽ", "Đường thẳng (giữ Shift: thẳng góc)", "Mũi tên",
    "Khung chữ nhật (giữ Shift: vuông)", "Hình elip (giữ Shift: tròn)", "Bút đánh dấu",
    "Ghi chữ (Enter: xong, Shift+Enter: xuống dòng)", "Đánh số tự động", "Làm mờ / che thông tin",
    "Hoàn tác (Ctrl+Z)", "Làm lại (Ctrl+Y)", "Sao chép để dán vào chat (Enter hoặc Ctrl+C)",
    "Lưu nhanh và sao chép (Ctrl+S), chọn chỗ lưu (Ctrl+Shift+S)", "Đóng (Esc)",
];

const BLUE: u32 = 0xFF1E88E5;
const INK: u32 = 0xFF2B2B2B;

#[derive(Clone, Copy, PartialEq, Debug)]
pub enum Act { None, Redraw, Copy, Save, SaveAs, Close }

#[derive(Clone)]
struct Shape {
    tool: Tool,
    color: u32,
    size: usize,
    pts: Vec<(i32, i32)>,
    text: Vec<u16>,
    num: u32,
}

#[derive(Clone, Copy)]
enum Drag {
    None,
    New(i32, i32),
    Handle(i32, i32, RECT),
    Sel(i32, i32, RECT),
    Shape(usize, i32, i32),
    Draw,
}

pub struct Editor {
    shot: Canvas,
    dim: Canvas,
    pub back: Canvas,
    s: f32,
    mons: Vec<RECT>,
    wins: Vec<RECT>,
    hover: Option<RECT>,
    sel: Option<RECT>,
    drag: Drag,
    tool: Tool,
    color: usize,
    size: usize,
    shapes: Vec<Shape>,
    cur: Option<Shape>,
    undo: Vec<Vec<Shape>>,
    redo: Vec<Vec<Shape>>,
    tip: Option<usize>,
    mouse: (i32, i32),
}

pub fn rc(left: i32, top: i32, right: i32, bottom: i32) -> RECT {
    RECT { left, top, right, bottom }
}
fn inside(r: &RECT, x: i32, y: i32) -> bool {
    x >= r.left && x < r.right && y >= r.top && y < r.bottom
}
fn norm(a: (i32, i32), b: (i32, i32)) -> RECT {
    rc(a.0.min(b.0), a.1.min(b.1), a.0.max(b.0), a.1.max(b.1))
}
fn isect(a: &RECT, b: &RECT) -> RECT {
    rc(a.left.max(b.left), a.top.max(b.top), a.right.min(b.right), a.bottom.min(b.bottom))
}
fn same(a: &Option<RECT>, b: &Option<RECT>) -> bool {
    match (a, b) {
        (Some(a), Some(b)) => a.left == b.left && a.top == b.top && a.right == b.right && a.bottom == b.bottom,
        (None, None) => true,
        _ => false,
    }
}

impl Editor {
    /// `wins`: khung các cửa sổ, trên cùng đứng trước. `mons`: các màn hình.
    pub fn new(mut shot: Canvas, s: f32, mons: Vec<RECT>, wins: Vec<RECT>) -> Option<Editor> {
        let (w, h) = (shot.w, shot.h);
        let mut dim = Canvas::new(w, h)?;
        for (d, p) in dim.pixels().iter_mut().zip(shot.pixels().iter()) {
            *d = p >> 1 & 0x7F7F7F;
        }
        Some(Editor {
            shot, dim, back: Canvas::new(w, h)?, s, mons, wins, hover: None, sel: None, drag: Drag::None,
            tool: Move, color: 0, size: 1, shapes: vec![], cur: None, undo: vec![], redo: vec![], tip: None, mouse: (0, 0),
        })
    }

    fn px(&self, v: f32) -> i32 {
        (v * self.s).round() as i32
    }
    fn width(&self, sh: &Shape) -> f32 {
        let v = match sh.tool {
            Marker => [10.0, 18.0, 28.0],
            Text => [16.0, 22.0, 34.0],
            Number => [12.0, 16.0, 22.0],
            Mosaic => [8.0, 14.0, 22.0],
            _ => [2.0, 4.0, 8.0],
        };
        v[sh.size] * self.s
    }
    fn typing(&self) -> bool {
        matches!(&self.cur, Some(c) if c.tool == Text)
    }
    fn snapshot(&mut self) {
        self.undo.push(self.shapes.clone());
        self.redo.clear();
    }

    /// Chốt hình/chữ đang làm dở vào danh sách.
    fn commit(&mut self) {
        if let Some(c) = self.cur.take() {
            let keep = match c.tool {
                Text => c.text.iter().any(|&u| u > 32),
                Number | Pen | Marker => true,
                _ => c.pts[0] != c.pts[1],
            };
            if keep {
                self.snapshot();
                self.shapes.push(c);
            }
        }
    }

    fn step(&mut self, back: bool) {
        self.commit();
        let (from, to) = if back { (&mut self.undo, &mut self.redo) } else { (&mut self.redo, &mut self.undo) };
        if let Some(v) = from.pop() {
            to.push(std::mem::replace(&mut self.shapes, v));
        }
    }

    // ---------- Bố cục ----------
    fn bar(&self) -> Option<RECT> {
        let r = self.sel?;
        if matches!(self.drag, Drag::New(..) | Drag::Handle(..) | Drag::Sel(..)) {
            return None;
        }
        let m = self.mons.iter().find(|m| inside(m, r.right - 1, r.bottom - 1)).or(self.mons.first())?;
        let (c, gap) = (self.px(36.0), self.px(10.0));
        let (w, h, tip) = (c * 15, c * 2, self.px(30.0));
        let x = (r.right - w).min(m.right - w).max(m.left);
        let mut y = r.bottom + gap;
        if y + h + tip > m.bottom {
            y = r.top - h - gap;
            if y < m.top {
                y = (r.bottom.min(m.bottom) - h - tip - gap).max(m.top);
            }
        }
        Some(rc(x, y, x + w, y + h))
    }
    fn button(&self, bar: &RECT, i: usize) -> RECT {
        let c = self.px(36.0);
        let (col, row) = if i < B_COLOR { (i, 0) } else { (i - B_COLOR, 1) };
        let (x, y) = (bar.left + col as i32 * c, bar.top + row * c);
        rc(x, y, x + c, y + c)
    }
    fn hit_button(&self, x: i32, y: i32) -> Option<usize> {
        let b = self.bar()?;
        (0..B_END).find(|&i| inside(&self.button(&b, i), x, y))
    }
    fn hit_bar(&self, x: i32, y: i32) -> bool {
        self.bar().is_some_and(|b| inside(&b, x, y))
    }
    fn handles(r: &RECT) -> [(i32, i32, i32, i32); 8] {
        let (cx, cy) = ((r.left + r.right) / 2, (r.top + r.bottom) / 2);
        [
            (r.left, r.top, -1, -1), (cx, r.top, 0, -1), (r.right, r.top, 1, -1), (r.right, cy, 1, 0),
            (r.right, r.bottom, 1, 1), (cx, r.bottom, 0, 1), (r.left, r.bottom, -1, 1), (r.left, cy, -1, 0),
        ]
    }
    fn hit_handle(&self, x: i32, y: i32) -> Option<(i32, i32)> {
        let d = self.px(7.0);
        Self::handles(&self.sel?).iter().find(|h| (h.0 - x).abs() <= d && (h.1 - y).abs() <= d).map(|h| (h.2, h.3))
    }
    fn hit_shape(&self, x: i32, y: i32) -> Option<usize> {
        self.shapes.iter().rposition(|s| inside(&self.bounds(s), x, y))
    }
    fn bounds(&self, sh: &Shape) -> RECT {
        let w = self.width(sh);
        let p = sh.pts[0];
        if sh.tool == Text {
            let m = G::new(&self.back).measure(&Font::new("Segoe UI", w, true), &sh.text);
            return rc(p.0, p.1, p.0 + m.0 as i32, p.1 + m.1 as i32);
        }
        let pad = match sh.tool {
            Number => w as i32,
            Mosaic => 0,
            _ => w as i32 / 2 + self.px(4.0),
        };
        let mut r = rc(p.0, p.1, p.0, p.1);
        for q in &sh.pts {
            r = rc(r.left.min(q.0), r.top.min(q.1), r.right.max(q.0), r.bottom.max(q.1));
        }
        rc(r.left - pad, r.top - pad, r.right + pad, r.bottom + pad)
    }

    pub fn cursor(&self) -> *const u16 {
        let (x, y) = self.mouse;
        if self.sel.is_none() || matches!(self.drag, Drag::New(..)) {
            return IDC_CROSS;
        }
        if self.hit_bar(x, y) {
            return IDC_HAND;
        }
        let dir = if let Drag::Handle(a, b, _) = self.drag { Some((a, b)) } else { self.hit_handle(x, y) };
        match dir {
            Some((0, _)) => return IDC_SIZENS,
            Some((_, 0)) => return IDC_SIZEWE,
            Some((a, b)) => return if a == b { IDC_SIZENWSE } else { IDC_SIZENESW },
            None => {}
        }
        if !inside(&self.sel.unwrap(), x, y) {
            return if self.shapes.is_empty() && self.tool == Move { IDC_CROSS } else { IDC_ARROW };
        }
        match self.tool {
            Move => IDC_SIZEALL,
            Text => IDC_IBEAM,
            _ => IDC_CROSS,
        }
    }

    // ---------- Nhập liệu ----------
    pub fn press(&mut self, i: usize) -> Act {
        match i {
            0..=9 => {
                self.commit();
                self.tool = TOOLS[i];
            }
            B_UNDO => self.step(true),
            B_REDO => self.step(false),
            B_COPY => return Act::Copy,
            B_SAVE => return Act::Save,
            B_CLOSE => return Act::Close,
            _ => {
                if i < B_SIZE { self.color = i - B_COLOR } else { self.size = i - B_SIZE }
                if let Some(c) = &mut self.cur {
                    c.color = COLORS[self.color];
                    c.size = self.size;
                }
            }
        }
        Act::Redraw
    }

    pub fn down(&mut self, x: i32, y: i32) -> Act {
        self.mouse = (x, y);
        if let Some(i) = self.hit_button(x, y) {
            return self.press(i);
        }
        if self.hit_bar(x, y) {
            return Act::None;
        }
        let Some(r) = self.sel else {
            self.drag = Drag::New(x, y);
            return Act::None;
        };
        self.commit();
        if let Some((a, b)) = self.hit_handle(x, y) {
            self.drag = Drag::Handle(a, b, r);
        } else if !inside(&r, x, y) {
            if self.shapes.is_empty() && self.tool == Move {
                self.sel = None;
                self.hover = None;
                self.drag = Drag::New(x, y);
            }
        } else if self.tool == Move {
            self.drag = match self.hit_shape(x, y) {
                Some(i) => {
                    self.snapshot();
                    Drag::Shape(i, x, y)
                }
                None => Drag::Sel(x, y, r),
            };
        } else {
            let mut sh = Shape {
                tool: self.tool, color: COLORS[self.color], size: self.size,
                pts: vec![(x, y), (x, y)], text: vec![], num: 0,
            };
            match self.tool {
                Text => {
                    let h = self.width(&sh);
                    sh.pts = vec![(x, y - (h * 0.7) as i32)];
                    self.cur = Some(sh);
                }
                Number => {
                    sh.pts.truncate(1);
                    sh.num = self.shapes.iter().map(|s| s.num).max().unwrap_or(0) + 1;
                    self.cur = Some(sh);
                    self.drag = Drag::Draw;
                }
                _ => {
                    self.cur = Some(sh);
                    self.drag = Drag::Draw;
                }
            }
        }
        Act::Redraw
    }

    pub fn moved(&mut self, x: i32, y: i32, shift: bool) -> Act {
        self.mouse = (x, y);
        let full = rc(0, 0, self.shot.w, self.shot.h);
        match self.drag {
            Drag::None => {
                if self.sel.is_none() {
                    let h = self.wins.iter().find(|w| inside(w, x, y)).copied();
                    let changed = !same(&h, &self.hover);
                    self.hover = h;
                    return if changed { Act::Redraw } else { Act::None };
                }
                let t = self.hit_button(x, y).filter(|&i| i < B_COLOR);
                let changed = t != self.tip;
                self.tip = t;
                return if changed { Act::Redraw } else { Act::None };
            }
            Drag::New(a, b) => {
                let d = self.px(4.0);
                if self.sel.is_none() && (x - a).abs() < d && (y - b).abs() < d {
                    return Act::None;
                }
                self.sel = Some(isect(&norm((a, b), (x, y)), &full));
            }
            Drag::Handle(a, b, r) => {
                let l = if a < 0 { x } else { r.left };
                let rr = if a > 0 { x } else { r.right };
                let t = if b < 0 { y } else { r.top };
                let bb = if b > 0 { y } else { r.bottom };
                let n = isect(&norm((l, t), (rr, bb)), &full);
                if n.right > n.left && n.bottom > n.top {
                    self.sel = Some(n);
                }
            }
            Drag::Sel(a, b, r) => {
                let dx = (x - a).clamp(-r.left, full.right - r.right);
                let dy = (y - b).clamp(-r.top, full.bottom - r.bottom);
                self.sel = Some(rc(r.left + dx, r.top + dy, r.right + dx, r.bottom + dy));
            }
            Drag::Shape(i, a, b) => {
                for p in &mut self.shapes[i].pts {
                    *p = (p.0 + x - a, p.1 + y - b);
                }
                self.drag = Drag::Shape(i, x, y);
            }
            Drag::Draw => {
                let Some(c) = &mut self.cur else { return Act::None };
                match c.tool {
                    Pen | Marker => c.pts.push((x, y)),
                    Number => c.pts[0] = (x, y),
                    _ => {
                        let (ox, oy) = c.pts[0];
                        let (mut dx, mut dy) = (x - ox, y - oy);
                        if shift {
                            let m = dx.abs().max(dy.abs());
                            let line = matches!(c.tool, Line | Arrow);
                            if line && dx.abs() > dy.abs() * 2 {
                                dy = 0;
                            } else if line && dy.abs() > dx.abs() * 2 {
                                dx = 0;
                            } else {
                                dx = if dx < 0 { -m } else { m };
                                dy = if dy < 0 { -m } else { m };
                            }
                        }
                        c.pts[1] = (ox + dx, oy + dy);
                    }
                }
            }
        }
        Act::Redraw
    }

    pub fn up(&mut self) -> Act {
        match std::mem::replace(&mut self.drag, Drag::None) {
            Drag::None => return Act::None,
            Drag::New(..) => {
                // Bấm không kéo = lấy cả cửa sổ dưới chuột.
                let r = self.sel.or(self.hover);
                self.sel = r.filter(|r| r.right - r.left > 1 && r.bottom - r.top > 1);
            }
            Drag::Draw => self.commit(),
            _ => {}
        }
        Act::Redraw
    }

    pub fn right_click(&mut self) -> Act {
        if self.typing() {
            self.cur = None;
        } else if self.sel.is_some() && self.shapes.is_empty() {
            self.sel = None;
        } else if self.sel.is_none() {
            return Act::Close;
        }
        Act::Redraw
    }

    /// Phím điều khiển (mã phím ảo).
    pub fn key(&mut self, vk: u16, ctrl: bool, shift: bool) -> Act {
        let has = self.sel.is_some();
        match (vk, ctrl) {
            (0x1B, _) if self.typing() => self.cur = None,
            (0x1B, _) => return Act::Close,
            (0x0D, false) if self.typing() => {
                if shift {
                    self.cur.as_mut().unwrap().text.push(10);
                } else {
                    self.commit();
                }
            }
            (0x0D, _) | (0x43, true) if has => return Act::Copy,
            (0x53, true) if has => return if shift { Act::SaveAs } else { Act::Save },
            (0x5A, true) => self.step(!shift),
            (0x59, true) => self.step(false),
            _ => return Act::None,
        }
        Act::Redraw
    }

    pub fn char(&mut self, u: u16) -> Act {
        let Some(c) = self.cur.as_mut().filter(|c| c.tool == Text) else { return Act::None };
        if u == 8 {
            // Xóa cả cặp surrogate (emoji).
            if matches!(c.text.pop(), Some(0xDC00..=0xDFFF)) {
                c.text.pop();
            }
        } else if u >= 32 && u != 127 {
            c.text.push(u);
        } else {
            return Act::None;
        }
        Act::Redraw
    }

    /// Ảnh cuối cùng: pixel 0x00RRGGBB từ trên xuống.
    pub fn export(&mut self) -> Option<(Vec<u32>, i32, i32)> {
        self.commit();
        let r = self.sel?;
        self.render(false);
        let w = self.back.w;
        let px = self.back.pixels();
        let mut out = Vec::with_capacity(((r.right - r.left) * (r.bottom - r.top)) as usize);
        for y in r.top..r.bottom {
            out.extend(px[(y * w + r.left) as usize..(y * w + r.right) as usize].iter().map(|p| p & 0xFFFFFF));
        }
        Some((out, r.right - r.left, r.bottom - r.top))
    }

    // ---------- Vẽ ----------
    fn draw_shape(&mut self, sh: &Shape, clip: &RECT) {
        let w = self.width(sh);
        let p = sh.pts[0];
        if sh.tool == Mosaic {
            let r = isect(&norm(p, sh.pts[1]), clip);
            if r.right > r.left && r.bottom > r.top {
                self.back.mosaic(&r, w as i32);
            }
            return;
        }
        let g = G::new(&self.back);
        g.clip(clip);
        let f = |p: (i32, i32)| (p.0 as f32, p.1 as f32);
        let (x, y) = f(p);
        match sh.tool {
            Pen | Line => g.lines(sh.color, w, &sh.pts.iter().map(|&p| f(p)).collect::<Vec<_>>(), true),
            Marker => g.lines(sh.color & 0xFFFFFF | 0x66000000, w, &sh.pts.iter().map(|&p| f(p)).collect::<Vec<_>>(), true),
            Arrow => {
                let e = f(sh.pts[1]);
                let (dx, dy) = (e.0 - x, e.1 - y);
                let len = dx.hypot(dy);
                if len < 1.0 {
                    return;
                }
                let (ux, uy) = (dx / len, dy / len);
                let h = (w * 3.0 + 8.0 * self.s).min(len);
                let b = (e.0 - ux * h, e.1 - uy * h);
                let k = h * 0.5;
                g.lines(sh.color, w, &[(x, y), (b.0 + ux, b.1 + uy)], true);
                g.polygon(sh.color, &[e, (b.0 - uy * k, b.1 + ux * k), (b.0 + uy * k, b.1 - ux * k)]);
            }
            Rect => g.rect(sh.color, w, &norm(p, sh.pts[1]), false),
            Ellipse => g.ellipse(sh.color, w, &norm(p, sh.pts[1])),
            Text => g.text(sh.color, &Font::new("Segoe UI", w, true), &sh.text, x, y),
            Number => {
                let white = sh.color == 0xFFFFFFFF;
                g.disc(if white { INK } else { 0xFFFFFFFF }, x, y, w + 1.5 * self.s);
                g.disc(sh.color, x, y, w);
                let r = w as i32 * 2;
                let k = if sh.num > 99 { 0.8 } else { 1.1 };
                let ink = if white || sh.color == COLORS[2] { INK } else { 0xFFFFFFFF };
                g.text_center(ink, &Font::new("Segoe UI", w * k, true), &sh.num.to_string(), &rc(p.0 - r, p.1 - r, p.0 + r, p.1 + r));
            }
            _ => {}
        }
    }

    pub fn render(&mut self, chrome: bool) {
        self.back.blit(&rc(0, 0, self.back.w, self.back.h), &self.dim);
        let Some(r) = self.sel.or(self.hover) else { return };
        self.back.blit(&r, &self.shot);
        if self.sel.is_some() {
            let shapes = std::mem::take(&mut self.shapes);
            for s in &shapes {
                self.draw_shape(s, &r);
            }
            self.shapes = shapes;
            if let Some(c) = self.cur.take() {
                self.draw_shape(&c, &r);
                self.cur = Some(c);
            }
        }
        if chrome {
            self.draw_chrome(&r);
        }
    }

    fn label(&self, g: &G, s: &str, x: i32, y: i32, up: bool, m: &RECT) {
        let font = Font::new("Segoe UI", 12.0 * self.s, false);
        let t: Vec<u16> = s.encode_utf16().collect();
        let (w, h, _) = g.measure(&font, &t);
        let (w, h) = (w as i32 + self.px(8.0), h as i32 + self.px(6.0));
        let x = x.min(m.right - w).max(m.left);
        let y = if up && y - h >= m.top { y - h } else { y };
        g.fill(0xF02B2B2B, &rc(x, y, x + w, y + h));
        g.text(0xFFFFFFFF, &font, &t, (x + self.px(4.0)) as f32, (y + self.px(3.0)) as f32);
    }

    fn draw_chrome(&self, r: &RECT) {
        let g = G::new(&self.back);
        let full = rc(0, 0, self.back.w, self.back.h);
        let mon = *self.mons.iter().find(|m| inside(m, r.left, r.top)).unwrap_or(&full);
        g.rect(BLUE, 1.5 * self.s, r, false);
        self.label(&g, &format!("{} × {}", r.right - r.left, r.bottom - r.top), r.left, r.top - self.px(4.0), true, &mon);
        if self.sel.is_none() {
            return;
        }
        for h in Self::handles(r) {
            g.disc(0xFFFFFFFF, h.0 as f32, h.1 as f32, 4.5 * self.s);
            g.disc(BLUE, h.0 as f32, h.1 as f32, 3.5 * self.s);
        }
        if let Some(c) = self.cur.as_ref().filter(|c| c.tool == Text) {
            // Khung + con trỏ nhập chữ.
            let em = self.width(c);
            let font = Font::new("Segoe UI", em, true);
            let b = self.bounds(c);
            g.rect(BLUE, 1.0, &rc(b.left, b.top, b.right.max(b.left + em as i32), b.bottom), true);
            let line = c.text.iter().filter(|&&u| u == 10).count();
            let start = c.text.iter().rposition(|&u| u == 10).map_or(0, |i| i + 1);
            let (w, _, lh) = g.measure(&font, &c.text[start..]);
            let x = b.left as f32 + if start == c.text.len() { em * 0.17 } else { w - em * 0.17 };
            let y = b.top as f32 + lh * line as f32;
            g.lines(c.color, 1.5 * self.s, &[(x, y + lh * 0.12), (x, y + lh * 0.9)], false);
        }
        if let Some(b) = self.bar() {
            self.draw_bar(&g, &b);
        }
    }

    fn draw_bar(&self, g: &G, bar: &RECT) {
        g.fill(0xFFF5F5F5, bar);
        g.rect(0xFFBDBDBD, 1.0, &rc(bar.left - 1, bar.top - 1, bar.right, bar.bottom), false);
        let icons = Font::new("Segoe MDL2 Assets", 17.0 * self.s, false);
        let bold = Font::new("Segoe UI", 13.0 * self.s, true);
        for i in 0..B_END {
            let b = self.button(bar, i);
            let on = match i {
                0..=9 => TOOLS[i] == self.tool,
                B_COLOR..=21 => i - B_COLOR == self.color,
                B_SIZE.. => i - B_SIZE == self.size,
                _ => false,
            };
            if i == B_COPY {
                g.fill(0xFF1565C0, &b);
            } else if on {
                g.fill(0xFFBBDEFB, &b);
            } else if self.tip == Some(i) {
                g.fill(0xFFE0E0E0, &b);
            }
            let (cx, cy) = ((b.left + b.right) as f32 / 2.0, (b.top + b.bottom) as f32 / 2.0);
            let d = 8.0 * self.s;
            let w = 1.8 * self.s;
            let di = d as i32;
            let (ix, iy) = (cx as i32, cy as i32);
            let glyph = |s: &str, c: u32| g.text_center(c, &icons, s, &b);
            match i {
                0 => glyph("\u{E7C2}", INK),
                1 => glyph("\u{E70F}", INK),
                2 => g.lines(INK, w, &[(cx - d, cy + d), (cx + d, cy - d)], true),
                3 => {
                    g.lines(INK, w, &[(cx - d, cy + d), (cx + d * 0.5, cy - d * 0.5)], true);
                    g.polygon(INK, &[(cx + d, cy - d), (cx + d * 0.75, cy + d * 0.15), (cx - d * 0.15, cy - d * 0.75)]);
                }
                4 => g.rect(INK, w, &rc(ix - di, iy - di * 3 / 4, ix + di, iy + di * 3 / 4), false),
                5 => g.ellipse(INK, w, &rc(ix - di, iy - di * 3 / 4, ix + di, iy + di * 3 / 4)),
                6 => {
                    g.lines(0xFFFFE082, 5.0 * self.s, &[(cx - d, cy + d), (cx + d, cy + d)], true);
                    glyph("\u{E7E6}", INK);
                }
                7 => g.text_center(INK, &bold, "Text", &b),
                8 => {
                    g.disc(INK, cx, cy, d * 1.15);
                    g.text_center(0xFFFFFFFF, &bold, "1", &b);
                }
                9 => {
                    let q = (di / 2).max(1);
                    for n in 0..16 {
                        let (x, y) = (ix - 2 * q + n % 4 * q, iy - 2 * q + n / 4 * q);
                        let c = if (n % 4 + n / 4) % 2 == 0 { INK } else { 0xFFBDBDBD };
                        g.fill(c, &rc(x, y, x + q, y + q));
                    }
                }
                B_UNDO => glyph("\u{E7A7}", if self.undo.is_empty() { 0xFFBDBDBD } else { INK }),
                B_REDO => glyph("\u{E7A6}", if self.redo.is_empty() { 0xFFBDBDBD } else { INK }),
                B_COPY => glyph("\u{E8C8}", 0xFFFFFFFF),
                B_SAVE => glyph("\u{E74E}", INK),
                B_CLOSE => glyph("\u{E711}", 0xFFE53935),
                B_COLOR..=21 => {
                    g.disc(0xFF757575, cx, cy, d * 1.2);
                    g.disc(COLORS[i - B_COLOR], cx, cy, d * 1.2 - self.s);
                }
                _ => g.lines(INK, [2.0, 4.0, 8.0][i - B_SIZE] * self.s, &[(cx - d, cy), (cx + d, cy)], true),
            }
        }
        if let Some(i) = self.tip {
            let m = self.mons.iter().find(|m| inside(m, bar.left, bar.top)).copied().unwrap_or(*bar);
            self.label(g, TIPS[i], bar.left, bar.bottom + self.px(4.0), false, &m);
        }
    }

    /// Chép khung hình đã dựng ra màn hình.
    pub fn present(&self, dc: windows_sys::Win32::Graphics::Gdi::HDC) {
        unsafe {
            BitBlt(dc, 0, 0, self.back.w, self.back.h, self.back.dc, 0, 0, SRCCOPY);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn editor(w: i32, h: i32) -> Editor {
        gdiplus_init();
        let mut c = Canvas::new(w, h).unwrap();
        for (i, p) in c.pixels().iter_mut().enumerate() {
            let (x, y) = (i as i32 % w, i as i32 / w);
            // Nền sáng có sọc chữ giả để thấy rõ hiệu ứng làm mờ.
            *p = if y / 6 % 5 == 0 && x / 3 % 3 != 0 { 0x303030 } else { 0xF8F8F8 };
        }
        Editor::new(c, 1.0, vec![rc(0, 0, w, h)], vec![rc(50, 60, 350, 260)]).unwrap()
    }
    fn drag(e: &mut Editor, a: (i32, i32), b: (i32, i32)) {
        e.moved(a.0, a.1, false);
        e.down(a.0, a.1);
        e.moved((a.0 + b.0) / 2, (a.1 + b.1) / 2, false);
        e.moved(b.0, b.1, false);
        e.up();
    }
    fn tool(e: &mut Editor, i: usize) {
        let r = e.button(&e.bar().unwrap(), i);
        e.down(r.left + 5, r.top + 5);
        e.up();
    }
    fn typed(e: &mut Editor, s: &str) {
        for u in s.encode_utf16() {
            e.char(u);
        }
    }
    fn dump(e: &mut Editor, name: &str) {
        e.render(true);
        let (w, h) = (e.back.w, e.back.h);
        std::fs::create_dir_all("target/shots").unwrap();
        assert!(save_png(e.back.pixels(), w, h, wide(&format!("target/shots/{name}.png")).as_ptr()));
    }

    #[test]
    fn full_flow() {
        let mut e = editor(1200, 700);
        drag(&mut e, (100, 80), (1000, 500));
        tool(&mut e, 4);
        drag(&mut e, (150, 120), (330, 180));
        tool(&mut e, 3);
        drag(&mut e, (420, 300), (340, 190));
        tool(&mut e, 5);
        drag(&mut e, (500, 110), (640, 190));
        tool(&mut e, 2);
        drag(&mut e, (660, 110), (760, 190));
        tool(&mut e, 1);
        drag(&mut e, (780, 110), (860, 190));
        tool(&mut e, 6);
        drag(&mut e, (500, 230), (700, 230));
        tool(&mut e, 9);
        drag(&mut e, (720, 220), (950, 330));
        tool(&mut e, 8);
        for p in [(140, 110), (480, 110), (700, 210)] {
            drag(&mut e, p, p);
        }
        assert_eq!(e.shapes.iter().map(|s| s.num).max(), Some(3));
        tool(&mut e, 7);
        e.down(300, 330);
        e.up();
        typed(&mut e, "Đơn này bị lỗix");
        e.char(8);
        e.key(0x0D, false, true);
        typed(&mut e, "Bấm đây ");
        e.moved(e.button(&e.bar().unwrap(), B_COPY).left + 4, e.bar().unwrap().top + 4, false);
        dump(&mut e, "flow");
        e.key(0x0D, false, false);
        assert!(!e.typing());
        assert_eq!(e.shapes.len(), 11);
        assert_eq!(String::from_utf16_lossy(&e.shapes[10].text), "Đơn này bị lỗi\nBấm đây ");
        assert_eq!(e.key(0x0D, false, false), Act::Copy);
        let (px, w, h) = e.export().unwrap();
        assert_eq!((w, h, px.len()), (900, 420, 900 * 420));
        // Vùng làm mờ: cả ô cùng một màu, không còn điểm ảnh gốc.
        let at = |x: i32, y: i32| px[((y - 80) * w + x - 100) as usize];
        assert_eq!(at(721, 235), at(730, 245));
        assert_ne!(at(721, 235), 0xF8F8F8);
        assert_ne!(at(721, 235), 0x303030);
    }

    /// Dựng ảnh minh họa cho README (dữ liệu giả): target/shots/demo.png
    #[test]
    fn demo_image() {
        gdiplus_init();
        let (w, h) = (1280, 720);
        let mut c = Canvas::new(w, h).unwrap();
        c.pixels().fill(0xEEF1F5);
        {
            let g = G::new(&c);
            let (f, b, big) = (Font::new("Segoe UI", 15.0, false), Font::new("Segoe UI", 15.0, true), Font::new("Segoe UI", 24.0, true));
            let t = |s: &str, x: i32, y: i32, f: &Font, c: u32| g.text(c, f, &s.encode_utf16().collect::<Vec<_>>(), x as f32, y as f32);
            g.fill(0xFF263238, &rc(0, 0, w, 52));
            t("Thư viện mẫu", 24, 14, &b, 0xFFFFFFFF);
            g.fill(0xFFFFFFFF, &rc(0, 52, 190, h));
            for (i, s) in ["Tổng quan", "Mượn sách", "Bạn đọc", "Báo cáo"].iter().enumerate() {
                t(s, 24, 80 + i as i32 * 44, if i == 1 { &b } else { &f }, if i == 1 { 0xFF1565C0 } else { 0xFF455A64 });
            }
            t("Phiếu mượn hôm nay", 220, 76, &big, 0xFF263238);
            g.fill(0xFFFFFFFF, &rc(220, 130, 1250, 560));
            let cols = [250, 390, 600, 790, 1010];
            for (s, x) in ["Mã phiếu", "Bạn đọc", "Điện thoại", "Hạn trả", "Trạng thái"].iter().zip(cols) {
                t(s, x, 148, &b, 0xFF78909C);
            }
            for i in 0..7 {
                let y = 200 + i * 50;
                g.fill(0xFFE3E7EB, &rc(240, y - 12, 1230, y - 11));
                t(&format!("PM-{:03}", i + 1), cols[0], y, &b, 0xFF263238);
                t(&format!("Bạn đọc {}", i + 1), cols[1], y, &f, 0xFF263238);
                t(&format!("0900 000 {:03}", i + 1), cols[2], y, &f, 0xFF263238);
                t(&format!("{:02}/01/2027", i + 3), cols[3], y, &f, 0xFF263238);
                let (s, k) = if i == 2 { ("Quá hạn", 0xFFC62828) } else { ("Đang mượn", 0xFF2E7D32) };
                t(s, cols[4], y, &b, k);
            }
        }
        let mut e = Editor::new(c, 1.0, vec![rc(0, 0, w, h)], vec![]).unwrap();
        drag(&mut e, (230, 136), (1240, 550));
        tool(&mut e, 9);
        drag(&mut e, (592, 194), (712, 530));
        tool(&mut e, 4);
        drag(&mut e, (1000, 292), (1090, 330));
        tool(&mut e, 3);
        drag(&mut e, (1120, 400), (1082, 338));
        tool(&mut e, 8);
        drag(&mut e, (1000, 290), (1000, 290));
        drag(&mut e, (774, 312), (774, 312));
        tool(&mut e, 6);
        drag(&mut e, (796, 312), (872, 312));
        tool(&mut e, 7);
        e.down(1090, 422);
        e.up();
        typed(&mut e, "Cần nhắc trả");
        e.key(0x0D, false, false);
        e.moved(e.button(&e.bar().unwrap(), B_COPY).left + 4, e.bar().unwrap().top + 4, false);
        assert_eq!(e.shapes.len(), 7);
        dump(&mut e, "demo");
    }

    #[test]
    fn undo_redo_and_numbering() {
        let mut e = editor(1200, 700);
        drag(&mut e, (100, 80), (1000, 500));
        tool(&mut e, 8);
        drag(&mut e, (200, 200), (200, 200));
        drag(&mut e, (300, 200), (300, 200));
        e.key(0x5A, true, false);
        assert_eq!(e.shapes.len(), 1);
        e.key(0x59, true, false);
        assert_eq!(e.shapes.len(), 2);
        e.key(0x5A, true, false);
        drag(&mut e, (400, 200), (400, 200));
        assert_eq!(e.shapes.last().unwrap().num, 2);
        assert!(e.redo.is_empty());
        // Di chuyển chú thích rồi hoàn tác.
        tool(&mut e, 0);
        drag(&mut e, (400, 200), (450, 260));
        assert_eq!(e.shapes[1].pts[0], (450, 260));
        e.key(0x5A, true, false);
        assert_eq!(e.shapes[1].pts[0], (400, 200));
    }

    #[test]
    fn selection() {
        let mut e = editor(1200, 700);
        // Bấm một phát = chọn cửa sổ dưới chuột.
        drag(&mut e, (100, 100), (100, 100));
        let r = e.sel.unwrap();
        assert_eq!((r.left, r.top, r.right, r.bottom), (50, 60, 350, 260));
        // Kéo góc qua phía đối diện vẫn hợp lệ, không vượt màn hình.
        drag(&mut e, (350, 260), (10, 20));
        let r = e.sel.unwrap();
        assert_eq!((r.left, r.top, r.right, r.bottom), (10, 20, 50, 60));
        drag(&mut e, (30, 40), (-500, -500));
        let r = e.sel.unwrap();
        assert_eq!((r.left, r.top, r.right, r.bottom), (0, 0, 40, 40));
        assert_eq!(e.right_click(), Act::Redraw);
        assert!(e.sel.is_none() && e.export().is_none());
        assert_eq!(e.right_click(), Act::Close);
    }

    /// Vùng chọn hẹp hơn thanh công cụ, màn hình 125%: nút Lưu vẫn bấm trúng.
    #[test]
    fn save_button_on_narrow_selection() {
        let mut e = editor(1920, 1080);
        e.s = 1.25;
        drag(&mut e, (200, 200), (501, 403));
        let r = e.sel.unwrap();
        assert_eq!((r.left, r.top, r.right, r.bottom), (200, 200, 501, 403));
        assert_eq!(e.down(594, 425), Act::Save);
        assert_eq!(e.key(0x53, true, false), Act::Save);
        assert_eq!(e.key(0x53, true, true), Act::SaveAs);
    }

    #[test]
    fn toolbar_stays_on_screen() {
        for (a, b) in [((0, 0), (1200, 700)), ((0, 400), (300, 699)), ((900, 5), (1199, 60)), ((2, 2), (30, 30))] {
            let mut e = editor(1200, 700);
            drag(&mut e, a, b);
            let r = e.bar().unwrap();
            assert!(r.left >= 0 && r.top >= 0 && r.right <= 1200 && r.bottom <= 700, "{a:?} {b:?}");
        }
    }
}
