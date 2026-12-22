//! Drawing on the frozen screen of a region screenshot: pen, arrow, box
//! and text. Only what's drawn and how; the mouse and keys are in region.rs.

use std::cell::Cell;
use std::ptr::null_mut;

use windows::core::w;
use windows::Win32::Foundation::{COLORREF, POINT, RECT};
use windows::Win32::Graphics::Gdi::{
    CreateFontW, CreateSolidBrush, DeleteObject, DrawTextW, FillRect, SelectObject, SetBkMode,
    SetTextColor, TextOutW, DT_CALCRECT, DT_LEFT, DT_NOPREFIX, DT_SINGLELINE, DT_VCENTER, HDC,
    HFONT, TRANSPARENT,
};
use windows::Win32::Graphics::GdiPlus::{
    DashCapRound, FillModeAlternate, GdipCreateFromHDC, GdipCreatePen1, GdipCreateSolidFill,
    GdipDeleteBrush, GdipDeleteGraphics, GdipDeletePen, GdipDrawLinesI, GdipDrawRectangleI,
    GdipFillPolygonI, GdipSetPenLineCap197819, GdipSetPenLineJoin, GdipSetSmoothingMode,
    GdiplusShutdown, GdiplusStartup, GdiplusStartupInput, GpGraphics, GpPen, GpSolidFill,
    LineCapRound, LineJoinRound, Point, SmoothingModeAntiAlias, UnitPixel,
};

#[derive(Clone, Copy, PartialEq, Debug)]
pub enum Tool {
    Pen,
    Arrow,
    Box,
    Text,
}

impl Tool {
    /// The number keys 1-4.
    pub fn from_key(vk: usize) -> Option<Self> {
        Some(match vk {
            0x31 | 0x61 => Tool::Pen,
            0x32 | 0x62 => Tool::Arrow,
            0x33 | 0x63 => Tool::Box,
            0x34 | 0x64 => Tool::Text,
            _ => return None,
        })
    }

    fn name(self) -> &'static str {
        match self {
            Tool::Pen => "Pen",
            Tool::Arrow => "Arrow",
            Tool::Box => "Box",
            Tool::Text => "Text",
        }
    }
}

/// 0xRRGGBB, in the order the C key goes through them.
const COLORS: [u32; 6] = [0xFF3333, 0xFFD21F, 0x3DDC4B, 0x3D9BFF, 0xFFFFFF, 0x000000];
const SIZES: [i32; 7] = [2, 3, 4, 6, 9, 14, 20];

#[derive(Clone, Copy, PartialEq, Debug)]
pub struct Style {
    pub tool: Tool,
    color: usize,
    size: usize,
}

/// The last choice, kept until Yank quits.
static LAST: std::sync::Mutex<Style> =
    std::sync::Mutex::new(Style { tool: Tool::Pen, color: 0, size: 2 });

impl Style {
    pub fn last() -> Self {
        *LAST.lock().unwrap_or_else(|e| e.into_inner())
    }

    pub fn remember(self) {
        *LAST.lock().unwrap_or_else(|e| e.into_inner()) = self;
    }

    pub fn next_color(&mut self) {
        self.color = (self.color + 1) % COLORS.len();
    }

    pub fn resize(&mut self, bigger: bool) {
        let step = if bigger { self.size + 1 } else { self.size.saturating_sub(1) };
        self.size = step.min(SIZES.len() - 1);
    }

    fn rgb(self) -> u32 {
        COLORS[self.color]
    }

    fn px(self) -> i32 {
        SIZES[self.size]
    }

    /// Text height for the same wheel steps.
    fn font_px(self) -> i32 {
        12 + self.px() * 4
    }
}

/// One thing drawn.
pub struct Item {
    pub style: Style,
    /// Pen: the whole line. Arrow and box: start and end. Text: top left.
    points: Vec<POINT>,
    text: Vec<u16>,
}

impl Item {
    pub fn new(style: Style, at: POINT) -> Self {
        Self { style, points: vec![at], text: Vec::new() }
    }

    pub fn drag_to(&mut self, at: POINT) {
        if self.style.tool != Tool::Pen {
            self.points.truncate(1);
        }
        if self.points.last() != Some(&at) {
            self.points.push(at);
        }
    }

    /// Moved far enough to be a drag, not a click?
    pub fn dragged(&self) -> bool {
        let a = self.points[0];
        self.points.iter().any(|p| (p.x - a.x).abs() >= 3 || (p.y - a.y).abs() >= 3)
    }

    /// A typed character (UTF-16), or backspace.
    pub fn type_char(&mut self, c: u16) {
        if c == 8 {
            // A character outside the basic plane is two units.
            if self.text.pop().is_some_and(|u| (0xDC00..0xE000).contains(&u)) {
                self.text.pop();
            }
        } else if c >= 32 && c != 127 {
            self.text.push(c);
        }
    }

    pub fn is_empty_text(&self) -> bool {
        self.style.tool == Tool::Text && self.text.iter().all(|&c| c == 32)
    }

    /// The part of the screen it can cover (not for text).
    pub fn bounds(&self) -> RECT {
        let m = self.style.px() * 4 + 12; // arrow heads stick out
        let (xs, ys) = (self.points.iter().map(|p| p.x), self.points.iter().map(|p| p.y));
        RECT {
            left: xs.clone().min().unwrap_or(0) - m,
            top: ys.clone().min().unwrap_or(0) - m,
            right: xs.max().unwrap_or(0) + m,
            bottom: ys.max().unwrap_or(0) + m,
        }
    }

    /// `typing`: show a cursor after the text.
    pub fn draw(&self, dc: HDC, typing: bool) {
        unsafe {
            if self.style.tool == Tool::Text {
                self.draw_text(dc, typing);
            } else {
                self.draw_shape(dc);
            }
        }
    }

    unsafe fn draw_text(&self, dc: HDC, typing: bool) {
        let mut text = self.text.clone();
        if typing {
            text.push(b'|' as u16);
        }
        let font = font(self.style.font_px(), 600);
        let old = SelectObject(dc, font);
        SetBkMode(dc, TRANSPARENT);
        let at = self.points[0];
        // A thin edge keeps it readable on any background.
        let edge = if self.style.rgb() == 0 { 0xFFFFFF } else { 0 };
        SetTextColor(dc, colorref(edge));
        for (dx, dy) in [(-1, 0), (1, 0), (0, -1), (0, 1)] {
            let _ = TextOutW(dc, at.x + dx, at.y + dy, &text);
        }
        SetTextColor(dc, colorref(self.style.rgb()));
        let _ = TextOutW(dc, at.x, at.y, &text);
        SelectObject(dc, old);
        let _ = DeleteObject(font);
    }

    unsafe fn draw_shape(&self, dc: HDC) {
        let argb = 0xFF00_0000 | self.style.rgb();
        let size = self.style.px();
        let mut g: *mut GpGraphics = null_mut();
        let mut pen: *mut GpPen = null_mut();
        GdipCreateFromHDC(dc, &mut g);
        GdipCreatePen1(argb, size as f32, UnitPixel, &mut pen);
        if !g.is_null() && !pen.is_null() {
            GdipSetSmoothingMode(g, SmoothingModeAntiAlias);
            GdipSetPenLineCap197819(pen, LineCapRound, LineCapRound, DashCapRound);
            GdipSetPenLineJoin(pen, LineJoinRound);
            let first = self.points[0];
            let last = self.points[self.points.len() - 1];
            match self.style.tool {
                Tool::Box => {
                    let (x, y) = (first.x.min(last.x), first.y.min(last.y));
                    let (w, h) = ((first.x - last.x).abs(), (first.y - last.y).abs());
                    GdipDrawRectangleI(g, pen, x, y, w, h);
                }
                Tool::Arrow => {
                    if let Some((neck, head)) = arrow_head(first, last, size) {
                        lines(g, pen, &[first, neck]);
                        let mut brush: *mut GpSolidFill = null_mut();
                        GdipCreateSolidFill(argb, &mut brush);
                        if !brush.is_null() {
                            let head = head.map(gdip_point);
                            GdipFillPolygonI(g, brush.cast(), head.as_ptr(), 3, FillModeAlternate);
                            GdipDeleteBrush(brush.cast());
                        }
                    }
                }
                _ => lines(g, pen, &self.points),
            }
        }
        if !pen.is_null() {
            GdipDeletePen(pen);
        }
        if !g.is_null() {
            GdipDeleteGraphics(g);
        }
    }
}

fn gdip_point(p: POINT) -> Point {
    Point { X: p.x, Y: p.y }
}

unsafe fn lines(g: *mut GpGraphics, pen: *mut GpPen, points: &[POINT]) {
    if points.len() >= 2 {
        let points: Vec<Point> = points.iter().copied().map(gdip_point).collect();
        GdipDrawLinesI(g, pen, points.as_ptr(), points.len() as i32);
    }
}

/// Where the line ends, and the head's corners (tip first).
fn arrow_head(from: POINT, tip: POINT, size: i32) -> Option<(POINT, [POINT; 3])> {
    let (dx, dy) = ((tip.x - from.x) as f32, (tip.y - from.y) as f32);
    let len = dx.hypot(dy);
    if len < 1.0 {
        return None;
    }
    let (ux, uy) = (dx / len, dy / len);
    let long = (size as f32 * 3.0 + 8.0).min(len);
    let half = long * 0.45;
    // `back` along the line from the tip, `side` across it.
    let at = |back: f32, side: f32| POINT {
        x: (tip.x as f32 - ux * back - uy * side).round() as i32,
        y: (tip.y as f32 - uy * back + ux * side).round() as i32,
    };
    // The line runs a little into the head so there's no gap.
    Some((at(long * 0.8, 0.0), [tip, at(long, half), at(long, -half)]))
}

fn colorref(rgb: u32) -> COLORREF {
    COLORREF((rgb & 0xFF) << 16 | (rgb & 0xFF00) | rgb >> 16)
}

/// Segoe UI, `px` high. Delete it after use.
pub fn font(px: i32, weight: i32) -> HFONT {
    // 4 = smooth grey edges (the clipboard and file have no subpixels to match).
    unsafe { CreateFontW(-px, 0, 0, 0, weight, 0, 0, 0, 1, 0, 0, 4, 0, w!("Segoe UI")) }
}

/// The help strip at the top of `monitor`. Never part of the screenshot.
pub fn draw_help(dc: HDC, monitor: RECT, style: Style) {
    const PAD: i32 = 12;
    const HEIGHT: i32 = 32;
    const SWATCH: i32 = 14;
    let text = format!(
        "{} {}     Left-drag: capture     Right-drag: draw     Enter: whole monitor     1-4: pen, arrow, box, text     C: colour     Wheel: size     Ctrl+Z: undo     Esc: cancel",
        style.tool.name(),
        style.px()
    );
    let mut text: Vec<u16> = text.encode_utf16().collect();
    unsafe {
        let font = font(15, 400);
        let old = SelectObject(dc, font);
        let mut size = RECT::default();
        DrawTextW(dc, &mut text, &mut size, DT_CALCRECT | DT_SINGLELINE | DT_NOPREFIX);

        let width = size.right + SWATCH + PAD * 3;
        let left = (monitor.left + (monitor.right - monitor.left - width) / 2).max(monitor.left);
        let top = monitor.top + 16;
        let strip = RECT { left, top, right: left + width, bottom: top + HEIGHT };
        fill(dc, strip, 0x18181C);
        let y = top + (HEIGHT - SWATCH) / 2;
        let swatch = RECT { left: left + PAD, top: y, right: left + PAD + SWATCH, bottom: y + SWATCH };
        // A light edge, or black wouldn't show.
        fill(dc, RECT { left: swatch.left - 1, top: y - 1, right: swatch.right + 1, bottom: swatch.bottom + 1 }, 0x9A9AA2);
        fill(dc, swatch, style.rgb());

        SetBkMode(dc, TRANSPARENT);
        SetTextColor(dc, COLORREF(0x00FF_FFFF));
        let mut area = RECT { left: swatch.right + PAD, ..strip };
        DrawTextW(dc, &mut text, &mut area, DT_LEFT | DT_VCENTER | DT_SINGLELINE | DT_NOPREFIX);
        SelectObject(dc, old);
        let _ = DeleteObject(font);
    }
}

unsafe fn fill(dc: HDC, r: RECT, rgb: u32) {
    let brush = CreateSolidBrush(colorref(rgb));
    FillRect(dc, &r, brush);
    let _ = DeleteObject(brush);
}

/// GDI+ (Windows' own smooth line drawing), loaded while selecting.
pub struct GdiPlus(Cell<usize>);

impl GdiPlus {
    pub fn start() -> Self {
        let mut token = 0;
        let input = GdiplusStartupInput { GdiplusVersion: 1, ..Default::default() };
        unsafe {
            GdiplusStartup(&mut token, &input, null_mut());
        }
        if token == 0 {
            warn!("region: GDI+ didn't start, no drawing");
        }
        Self(Cell::new(token))
    }
}

impl Drop for GdiPlus {
    fn drop(&mut self) {
        let token = self.0.take();
        if token != 0 {
            unsafe { GdiplusShutdown(token) };
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const PEN: Style = Style { tool: Tool::Pen, color: 0, size: 2 };

    #[test]
    fn a_pen_keeps_the_way_an_arrow_only_the_ends() {
        for (tool, points) in [(Tool::Pen, 3), (Tool::Arrow, 2)] {
            let mut i = Item::new(Style { tool, ..PEN }, POINT { x: 0, y: 0 });
            assert!(!i.dragged());
            i.drag_to(POINT { x: 5, y: 0 });
            i.drag_to(POINT { x: 5, y: 9 });
            assert!(i.dragged());
            assert_eq!(i.points.len(), points);
        }
    }

    #[test]
    fn typing_and_backspace() {
        let mut i = Item::new(Style { tool: Tool::Text, ..PEN }, POINT { x: 0, y: 0 });
        assert!(i.is_empty_text());
        for c in "a\u{1F600}".encode_utf16() {
            i.type_char(c);
        }
        assert_eq!(i.text.len(), 3);
        i.type_char(8);
        assert_eq!(i.text, [b'a' as u16]);
        i.type_char(27);
        assert!(!i.is_empty_text());
    }

    #[test]
    fn size_and_colour_stay_in_range() {
        let mut s = PEN;
        (0..20).for_each(|_| s.resize(true));
        assert_eq!(s.px(), 20);
        (0..20).for_each(|_| s.resize(false));
        assert_eq!(s.px(), 2);
        (0..COLORS.len()).for_each(|_| s.next_color());
        assert_eq!(s, Style { size: 0, ..PEN });
    }

    #[test]
    fn arrow_head_points_along_the_line() {
        let p = |x, y| POINT { x, y };
        let (neck, head) = arrow_head(p(0, 0), p(100, 0), 4).unwrap();
        assert_eq!((neck, head), (p(84, 0), [p(100, 0), p(80, 9), p(80, -9)]));
        assert!(arrow_head(p(1, 1), p(1, 1), 4).is_none());
    }
}
