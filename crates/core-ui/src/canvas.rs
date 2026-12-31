//! Fast pure-Rust software rasterizer writing directly into `slint::SharedPixelBuffer<Rgb8Pixel>`.
//! Avoids expensive dynamic Slint Path updates so software rendering holds 60 FPS on modest CPUs.

use core_dsp::{
    fft::RTA_BINS,
    separation::{ChordMeasure, GuitarVoicing, CIRCLE_OF_FIFTHS},
};
use slint::{Image, Rgb8Pixel, SharedPixelBuffer};

#[derive(Clone, Copy, Debug)]
pub struct Rgb {
    pub r: u8,
    pub g: u8,
    pub b: u8,
}

impl Rgb {
    pub const fn new(r: u8, g: u8, b: u8) -> Self {
        Self { r, g, b }
    }
    pub const fn hex(v: u32) -> Self {
        Self {
            r: ((v >> 16) & 0xFF) as u8,
            g: ((v >> 8) & 0xFF) as u8,
            b: (v & 0xFF) as u8,
        }
    }
}

pub const OPTICAL_BG: Rgb = Rgb::hex(0x141312);
pub const OPTICAL_BG_ALT: Rgb = Rgb::hex(0x121110);
pub const OPTICAL_GRID: Rgb = Rgb::hex(0x23211E);
pub const OPTICAL_LINE: Rgb = Rgb::hex(0x322F2B);
pub const OPTICAL_TEXT: Rgb = Rgb::hex(0xEAE6DE);
pub const OPTICAL_MUTED: Rgb = Rgb::hex(0x8E887E);
pub const VERMILION: Rgb = Rgb::hex(0xC94A1C);
pub const VERMILION_SOFT: Rgb = Rgb::hex(0xFDEBE4);
pub const FOREST_DARK: Rgb = Rgb::hex(0x1D7A54);
pub const FOREST_BRIGHT: Rgb = Rgb::hex(0x4FB380);
pub const TEAL_BRIGHT: Rgb = Rgb::hex(0x4FB3A2);
pub const AMBER: Rgb = Rgb::hex(0xD4882A);
pub const SLATE: Rgb = Rgb::hex(0x949BA6);
pub const PAPER_WHITE: Rgb = Rgb::hex(0xFFFFFF);
pub const PAPER_SUBTLE: Rgb = Rgb::hex(0xFAF8F4);
pub const PAPER_BORDER: Rgb = Rgb::hex(0xDFDBD2);
pub const INK_DARK: Rgb = Rgb::hex(0x1B1A18);

/// Pre-allocated RGB pixel canvas convertible to `slint::Image` without reallocating backing buffer.
pub struct Surface {
    pub buf: SharedPixelBuffer<Rgb8Pixel>,
    pub w: usize,
    pub h: usize,
}

impl Surface {
    pub fn new(w: u32, h: u32) -> Self {
        let ww = w.max(8);
        let hh = h.max(8);
        Self {
            buf: SharedPixelBuffer::new(ww, hh),
            w: ww as usize,
            h: hh as usize,
        }
    }

    pub fn to_image(&self) -> Image {
        Image::from_rgb8(self.buf.clone())
    }

    pub fn clear(&mut self, c: Rgb) {
        let p = Rgb8Pixel::new(c.r, c.g, c.b);
        self.buf.make_mut_slice().fill(p);
    }

    #[inline]
    pub fn set_px(&mut self, x: i32, y: i32, c: Rgb) {
        let w = self.w;
        let h = self.h;
        set_px_raw(self.buf.make_mut_slice(), w, h, x, y, c);
    }

    #[inline]
    pub fn blend_px(&mut self, x: i32, y: i32, c: Rgb, alpha: f32) {
        let w = self.w;
        let h = self.h;
        blend_px_raw(self.buf.make_mut_slice(), w, h, x, y, c, alpha);
    }

    pub fn fill_rect(&mut self, x0: i32, y0: i32, w: i32, h: i32, c: Rgb) {
        let xs = x0.max(0) as usize;
        let ys = y0.max(0) as usize;
        let xe = (x0 + w).clamp(0, self.w as i32) as usize;
        let ye = (y0 + h).clamp(0, self.h as i32) as usize;
        let p = Rgb8Pixel::new(c.r, c.g, c.b);
        let stride = self.w;
        let sl = self.buf.make_mut_slice();
        for y in ys..ye {
            sl[y * stride + xs..y * stride + xe].fill(p);
        }
    }

    pub fn blend_rect(&mut self, x0: i32, y0: i32, w: i32, h: i32, c: Rgb, alpha: f32) {
        let xs = x0.max(0);
        let ys = y0.max(0);
        let xe = (x0 + w).clamp(0, self.w as i32);
        let ye = (y0 + h).clamp(0, self.h as i32);
        let sw = self.w;
        let sh = self.h;
        let sl = self.buf.make_mut_slice();
        for y in ys..ye {
            for x in xs..xe {
                blend_px_raw(sl, sw, sh, x, y, c, alpha);
            }
        }
    }

    pub fn stroke_rect(&mut self, x0: i32, y0: i32, w: i32, h: i32, c: Rgb) {
        self.fill_rect(x0, y0, w, 1, c);
        self.fill_rect(x0, y0 + h - 1, w, 1, c);
        self.fill_rect(x0, y0, 1, h, c);
        self.fill_rect(x0 + w - 1, y0, 1, h, c);
    }

    pub fn fill_round_rect(&mut self, x0: i32, y0: i32, w: i32, h: i32, r: i32, c: Rgb) {
        let rr = r.min(w / 2).min(h / 2).max(0);
        let rr2 = (rr * rr) as f32;
        let sw = self.w;
        let sh = self.h;
        let sl = self.buf.make_mut_slice();
        for y in y0..(y0 + h) {
            for x in x0..(x0 + w) {
                let lx = (x - x0).min(x0 + w - 1 - x);
                let ly = (y - y0).min(y0 + h - 1 - y);
                if lx < rr && ly < rr {
                    let dx = (rr - lx) as f32;
                    let dy = (rr - ly) as f32;
                    if dx * dx + dy * dy <= rr2 {
                        set_px_raw(sl, sw, sh, x, y, c);
                    }
                } else {
                    set_px_raw(sl, sw, sh, x, y, c);
                }
            }
        }
    }

    pub fn hline(&mut self, x0: i32, x1: i32, y: i32, c: Rgb) {
        let (a, b) = if x0 <= x1 { (x0, x1) } else { (x1, x0) };
        self.fill_rect(a, y, b - a + 1, 1, c);
    }

    pub fn vline(&mut self, x: i32, y0: i32, y1: i32, c: Rgb) {
        let (a, b) = if y0 <= y1 { (y0, y1) } else { (y1, y0) };
        self.fill_rect(x, a, 1, b - a + 1, c);
    }

    pub fn vline_dashed(&mut self, x: i32, y0: i32, y1: i32, dash: i32, gap: i32, c: Rgb) {
        let period = (dash + gap).max(2);
        let start = y0.min(y1);
        let end = y0.max(y1);
        let sw = self.w;
        let sh = self.h;
        let sl = self.buf.make_mut_slice();
        let mut y = start;
        while y <= end {
            if (y - start) % period < dash {
                set_px_raw(sl, sw, sh, x, y, c);
            }
            y += 1;
        }
    }

    pub fn hline_dashed(&mut self, x0: i32, x1: i32, y: i32, dash: i32, gap: i32, c: Rgb) {
        let period = (dash + gap).max(2);
        let start = x0.min(x1);
        let end = x0.max(x1);
        let sw = self.w;
        let sh = self.h;
        let sl = self.buf.make_mut_slice();
        let mut x = start;
        while x <= end {
            if (x - start) % period < dash {
                set_px_raw(sl, sw, sh, x, y, c);
            }
            x += 1;
        }
    }

    pub fn line_thick(&mut self, x0: f32, y0: f32, x1: f32, y1: f32, thickness: f32, c: Rgb) {
        let dx = x1 - x0;
        let dy = y1 - y0;
        let steps = dx.abs().max(dy.abs()).ceil() as i32;
        let half = thickness * 0.5;
        let r = half.ceil() as i32;
        if steps == 0 {
            self.fill_circle(x0, y0, half, c);
            return;
        }
        let sw = self.w;
        let sh = self.h;
        let sl = self.buf.make_mut_slice();
        for i in 0..=steps {
            let t = i as f32 / steps as f32;
            let px = x0 + dx * t;
            let py = y0 + dy * t;
            let ix = px.round() as i32;
            let iy = py.round() as i32;
            for oy in -r..=r {
                for ox in -r..=r {
                    let fx = (ix + ox) as f32 - px;
                    let fy = (iy + oy) as f32 - py;
                    let dist = (fx * fx + fy * fy).sqrt();
                    if dist <= half {
                        set_px_raw(sl, sw, sh, ix + ox, iy + oy, c);
                    } else if dist <= half + 0.9 {
                        blend_px_raw(sl, sw, sh, ix + ox, iy + oy, c, (half + 0.9 - dist) / 0.9);
                    }
                }
            }
        }
    }

    pub fn fill_circle(&mut self, cx: f32, cy: f32, radius: f32, c: Rgb) {
        let r = (radius + 1.0).ceil() as i32;
        let ix = cx.round() as i32;
        let iy = cy.round() as i32;
        let sw = self.w;
        let sh = self.h;
        let sl = self.buf.make_mut_slice();
        for y in (iy - r)..=(iy + r) {
            for x in (ix - r)..=(ix + r) {
                let d = ((x as f32 - cx).powi(2) + (y as f32 - cy).powi(2)).sqrt();
                if d <= radius {
                    set_px_raw(sl, sw, sh, x, y, c);
                } else if d <= radius + 0.9 {
                    blend_px_raw(sl, sw, sh, x, y, c, (radius + 0.9 - d) / 0.9);
                }
            }
        }
    }

    /// Tiny crisp 5x7 ASCII bitmap text for optical instrument scales (zero external font deps).
    pub fn draw_text(&mut self, x: i32, y: i32, text: &str, color: Rgb, scale: i32) {
        let s = scale.max(1);
        let mut cx = x;
        for ch in text.chars() {
            let glyph = glyph_5x7(ch);
            for (row, bits) in glyph.iter().enumerate() {
                for col in 0..5 {
                    if (bits >> (4 - col)) & 1 == 1 {
                        self.fill_rect(cx + col * s, y + row as i32 * s, s, s, color);
                    }
                }
            }
            cx += 6 * s;
        }
    }

    pub fn draw_text_centered(&mut self, cx: i32, y: i32, text: &str, color: Rgb, scale: i32) {
        let tw = (text.chars().count() as i32 * 6 - 1) * scale.max(1);
        self.draw_text(cx - tw / 2, y, text, color, scale);
    }

    pub fn draw_text_right(&mut self, rx: i32, y: i32, text: &str, color: Rgb, scale: i32) {
        let tw = (text.chars().count() as i32 * 6 - 1) * scale.max(1);
        self.draw_text(rx - tw, y, text, color, scale);
    }
}

#[inline]
fn set_px_raw(sl: &mut [Rgb8Pixel], w: usize, h: usize, x: i32, y: i32, c: Rgb) {
    if x < 0 || y < 0 || x >= w as i32 || y >= h as i32 {
        return;
    }
    sl[y as usize * w + x as usize] = Rgb8Pixel::new(c.r, c.g, c.b);
}

#[inline]
fn blend_px_raw(sl: &mut [Rgb8Pixel], w: usize, h: usize, x: i32, y: i32, c: Rgb, alpha: f32) {
    if x < 0 || y < 0 || x >= w as i32 || y >= h as i32 {
        return;
    }
    let a = alpha.clamp(0.0, 1.0);
    let ia = 1.0 - a;
    let idx = y as usize * w + x as usize;
    let d = sl[idx];
    sl[idx] = Rgb8Pixel::new(
        (d.r as f32 * ia + c.r as f32 * a) as u8,
        (d.g as f32 * ia + c.g as f32 * a) as u8,
        (d.b as f32 * ia + c.b as f32 * a) as u8,
    );
}

fn glyph_5x7(ch: char) -> [u8; 7] {
    match ch {
        '0' => [0b01110, 0b10001, 0b10011, 0b10101, 0b11001, 0b10001, 0b01110],
        '1' => [0b00100, 0b01100, 0b00100, 0b00100, 0b00100, 0b00100, 0b01110],
        '2' => [0b01110, 0b10001, 0b00001, 0b00110, 0b01000, 0b10000, 0b11111],
        '3' => [0b11110, 0b00001, 0b00001, 0b01110, 0b00001, 0b00001, 0b11110],
        '4' => [0b00010, 0b00110, 0b01010, 0b10010, 0b11111, 0b00010, 0b00010],
        '5' => [0b11111, 0b10000, 0b11110, 0b00001, 0b00001, 0b10001, 0b01110],
        '6' => [0b00110, 0b01000, 0b10000, 0b11110, 0b10001, 0b10001, 0b01110],
        '7' => [0b11111, 0b00001, 0b00010, 0b00100, 0b01000, 0b01000, 0b01000],
        '8' => [0b01110, 0b10001, 0b10001, 0b01110, 0b10001, 0b10001, 0b01110],
        '9' => [0b01110, 0b10001, 0b10001, 0b01111, 0b00001, 0b00010, 0b01100],
        '-' | '−' => [0b00000, 0b00000, 0b00000, 0b11111, 0b00000, 0b00000, 0b00000],
        '+' => [0b00000, 0b00100, 0b00100, 0b11111, 0b00100, 0b00100, 0b00000],
        '=' => [0b00000, 0b00000, 0b11111, 0b00000, 0b11111, 0b00000, 0b00000],
        '<' => [0b00010, 0b00100, 0b01000, 0b10000, 0b01000, 0b00100, 0b00010],
        '>' => [0b01000, 0b00100, 0b00010, 0b00001, 0b00010, 0b00100, 0b01000],
        '°' => [0b00110, 0b01001, 0b00110, 0b00000, 0b00000, 0b00000, 0b00000],
        '%' => [0b11001, 0b11010, 0b00010, 0b00100, 0b01000, 0b01011, 0b10011],
        '!' => [0b00100, 0b00100, 0b00100, 0b00100, 0b00100, 0b00000, 0b00100],
        '?' => [0b01110, 0b10001, 0b00010, 0b00100, 0b00100, 0b00000, 0b00100],
        '.' | ',' => [0b00000, 0b00000, 0b00000, 0b00000, 0b00000, 0b01100, 0b01100],
        ':' => [0b00000, 0b01100, 0b01100, 0b00000, 0b01100, 0b01100, 0b00000],
        '/' => [0b00001, 0b00010, 0b00010, 0b00100, 0b01000, 0b01000, 0b10000],
        '#' | '♯' => [0b01010, 0b11111, 0b01010, 0b01010, 0b11111, 0b01010, 0b00000],
        '·' => [0b00000, 0b00000, 0b00000, 0b00100, 0b00000, 0b00000, 0b00000],
        'A' | 'À' => [0b01110, 0b10001, 0b10001, 0b11111, 0b10001, 0b10001, 0b10001],
        'B' => [0b11110, 0b10001, 0b10001, 0b11110, 0b10001, 0b10001, 0b11110],
        'C' | 'Ç' => [0b01110, 0b10001, 0b10000, 0b10000, 0b10000, 0b10001, 0b01110],
        'D' => [0b11100, 0b10010, 0b10001, 0b10001, 0b10001, 0b10010, 0b11100],
        'E' | 'É' | 'È' | 'Ê' => [0b11111, 0b10000, 0b10000, 0b11110, 0b10000, 0b10000, 0b11111],
        'F' => [0b11111, 0b10000, 0b10000, 0b11110, 0b10000, 0b10000, 0b10000],
        'G' => [0b01110, 0b10001, 0b10000, 0b10111, 0b10001, 0b10001, 0b01110],
        'H' => [0b10001, 0b10001, 0b10001, 0b11111, 0b10001, 0b10001, 0b10001],
        'I' | 'Î' => [0b01110, 0b00100, 0b00100, 0b00100, 0b00100, 0b00100, 0b01110],
        'J' => [0b00111, 0b00010, 0b00010, 0b00010, 0b10010, 0b10010, 0b01100],
        'K' => [0b10001, 0b10010, 0b10100, 0b11000, 0b10100, 0b10010, 0b10001],
        'L' => [0b10000, 0b10000, 0b10000, 0b10000, 0b10000, 0b10000, 0b11111],
        'M' => [0b10001, 0b11011, 0b10101, 0b10101, 0b10001, 0b10001, 0b10001],
        'N' => [0b10001, 0b11001, 0b10101, 0b10011, 0b10001, 0b10001, 0b10001],
        'O' | 'Ô' => [0b01110, 0b10001, 0b10001, 0b10001, 0b10001, 0b10001, 0b01110],
        'P' => [0b11110, 0b10001, 0b10001, 0b11110, 0b10000, 0b10000, 0b10000],
        'Q' => [0b01110, 0b10001, 0b10001, 0b10001, 0b10101, 0b10010, 0b01101],
        'R' => [0b11110, 0b10001, 0b10001, 0b11110, 0b10100, 0b10010, 0b10001],
        'S' => [0b01111, 0b10000, 0b10000, 0b01110, 0b00001, 0b00001, 0b11110],
        'T' => [0b11111, 0b00100, 0b00100, 0b00100, 0b00100, 0b00100, 0b00100],
        'U' | 'Ù' | 'Û' => [0b10001, 0b10001, 0b10001, 0b10001, 0b10001, 0b10001, 0b01110],
        'V' => [0b10001, 0b10001, 0b10001, 0b10001, 0b10001, 0b01010, 0b00100],
        'W' => [0b10001, 0b10001, 0b10001, 0b10101, 0b10101, 0b11011, 0b10001],
        'X' => [0b10001, 0b10001, 0b01010, 0b00100, 0b01010, 0b10001, 0b10001],
        'Y' => [0b10001, 0b10001, 0b01010, 0b00100, 0b00100, 0b00100, 0b00100],
        'Z' => [0b11111, 0b00001, 0b00010, 0b00100, 0b01000, 0b10000, 0b11111],
        'a' | 'à' | 'â' => [0b00000, 0b00000, 0b01110, 0b00001, 0b01111, 0b10001, 0b01111],
        'b' | '♭' => [0b10000, 0b10000, 0b11110, 0b10001, 0b10001, 0b10001, 0b11110],
        'c' | 'ç' => [0b00000, 0b00000, 0b01110, 0b10000, 0b10000, 0b10001, 0b01110],
        'd' => [0b00001, 0b00001, 0b01111, 0b10001, 0b10001, 0b10001, 0b01111],
        'e' | 'é' | 'è' | 'ê' => [0b00000, 0b00000, 0b01110, 0b10001, 0b11111, 0b10000, 0b01110],
        'f' => [0b00110, 0b01001, 0b01000, 0b11100, 0b01000, 0b01000, 0b01000],
        'g' => [0b00000, 0b01111, 0b10001, 0b01111, 0b00001, 0b00010, 0b01100],
        'h' => [0b10000, 0b10000, 0b11110, 0b10001, 0b10001, 0b10001, 0b10001],
        'i' | 'î' => [0b00100, 0b00000, 0b01100, 0b00100, 0b00100, 0b00100, 0b01110],
        'j' => [0b00010, 0b00000, 0b00110, 0b00010, 0b00010, 0b10010, 0b01100],
        'k' => [0b10000, 0b10000, 0b10010, 0b10100, 0b11000, 0b10100, 0b10010],
        'l' => [0b01100, 0b00100, 0b00100, 0b00100, 0b00100, 0b00100, 0b01110],
        'm' => [0b00000, 0b00000, 0b11010, 0b10101, 0b10101, 0b10001, 0b10001],
        'n' => [0b00000, 0b00000, 0b11110, 0b10001, 0b10001, 0b10001, 0b10001],
        'o' | 'ô' => [0b00000, 0b00000, 0b01110, 0b10001, 0b10001, 0b10001, 0b01110],
        'p' => [0b00000, 0b00000, 0b11110, 0b10001, 0b11110, 0b10000, 0b10000],
        'q' => [0b00000, 0b00000, 0b01111, 0b10001, 0b01111, 0b00001, 0b00001],
        'r' => [0b00000, 0b00000, 0b10110, 0b11001, 0b10000, 0b10000, 0b10000],
        '(' => [0b00010, 0b00100, 0b01000, 0b01000, 0b01000, 0b00100, 0b00010],
        ')' => [0b01000, 0b00100, 0b00010, 0b00010, 0b00010, 0b00100, 0b01000],
        's' => [0b00000, 0b00000, 0b01111, 0b10000, 0b01110, 0b00001, 0b11110],
        't' => [0b01000, 0b01000, 0b11100, 0b01000, 0b01000, 0b01001, 0b00110],
        'u' | 'ù' | 'û' => [0b00000, 0b00000, 0b10001, 0b10001, 0b10001, 0b10011, 0b01101],
        'v' => [0b00000, 0b00000, 0b10001, 0b10001, 0b10001, 0b01010, 0b00100],
        'w' => [0b00000, 0b00000, 0b10001, 0b10001, 0b10101, 0b11011, 0b10001],
        'x' | '×' => [0b00000, 0b00000, 0b10001, 0b01010, 0b00100, 0b01010, 0b10001],
        'y' => [0b00000, 0b00000, 0b10001, 0b10001, 0b01111, 0b00001, 0b01110],
        'z' => [0b00000, 0b00000, 0b11111, 0b00010, 0b00100, 0b01000, 0b11111],
        _ => [0; 7],
    }
}

/// 1. Live vocal pitch piano-roll (`Do3` .. `Do5`, MIDI 48..72) with left 2+3 vertical keyboard.
pub fn render_voice_pianoroll(
    surf: &mut Surface,
    history_midi: &[(f32, f32)], // (midi_float, abs_cents_off)
    target_midi: Option<f32>,
) {
    let w = surf.w as i32;
    let h = surf.h as i32;
    surf.clear(OPTICAL_BG);

    let kb_x = 5;
    let kb_w = 54;
    let pad_r = 16;
    let pad_t = 14;
    let pad_b = 18;
    let plot_x = kb_x + kb_w;
    let plot_w = (w - plot_x - pad_r).max(16);
    let plot_h = (h - pad_t - pad_b).max(16);

    let midi_lo = 48.0_f32; // C3
    let midi_hi = 72.0_f32; // C5
    let span = midi_hi - midi_lo;
    let midi_to_y = |m: f32| -> f32 {
        pad_t as f32 + ((midi_hi - m) / span) * plot_h as f32
    };

    // Subtle semitone stripes & octave lines
    let semi_h = (plot_h as f32 / span).ceil() as i32;
    for m in 48..=72 {
        let y = midi_to_y(m as f32).round() as i32;
        let pc = m % 12;
        let is_c = pc == 0;
        let is_black = matches!(pc, 1 | 3 | 6 | 8 | 10);
        if is_black {
            surf.fill_rect(plot_x, y - semi_h / 2, plot_w, semi_h, Rgb::hex(0x181715));
        }
        surf.hline(plot_x, w - pad_r, y, if is_c { Rgb::hex(0x2E2B27) } else { OPTICAL_GRID });
    }

    // Left vertical piano strip aligned strictly to `midi_to_y` (exact 2+3 black keys)
    const WHITE_MIDI: [i32; 15] = [48, 50, 52, 53, 55, 57, 59, 60, 62, 64, 65, 67, 69, 71, 72];
    for (i, &m) in WHITE_MIDI.iter().enumerate() {
        let y_top = if i + 1 < WHITE_MIDI.len() {
            ((midi_to_y(m as f32) + midi_to_y(WHITE_MIDI[i + 1] as f32)) * 0.5).round() as i32
        } else {
            (midi_to_y(m as f32) - semi_h as f32 * 0.5).round() as i32
        };
        let y_bot = if i > 0 {
            ((midi_to_y(m as f32) + midi_to_y(WHITE_MIDI[i - 1] as f32)) * 0.5).round() as i32
        } else {
            (midi_to_y(m as f32) + semi_h as f32 * 0.5).round() as i32
        };
        let hh = (y_bot - y_top).max(4);
        surf.fill_rect(kb_x, y_top, kb_w - 3, hh - 1, PAPER_WHITE);
        surf.stroke_rect(kb_x, y_top, kb_w - 3, hh, Rgb::hex(0xCFCAC0));
        if m % 12 == 0 {
            let lbl = match m {
                48 => "Do3",
                60 => "Do4",
                _ => "Do5",
            };
            surf.draw_text(kb_x + 22, y_top + hh / 2 - 3, lbl, INK_DARK, 1);
        }
    }
    // Black keys centered on exact semitone Y
    for m in 48..=72 {
        let pc = m % 12;
        if matches!(pc, 1 | 3 | 6 | 8 | 10) {
            let y = midi_to_y(m as f32).round() as i32;
            let bh = (semi_h - 1).max(6);
            surf.fill_rect(kb_x, y - bh / 2, (kb_w - 3) * 56 / 100, bh, Rgb::hex(0x1E1D1B));
        }
    }

    // Optional target vocalise guide line
    if let Some(tm) = target_midi {
        let ty = midi_to_y(tm).round() as i32;
        surf.hline_dashed(plot_x, w - pad_r, ty, 6, 4, Rgb::hex(0x4FB3A2));
    }

    // Bottom time ticks
    for i in 0..=12 {
        let tx = plot_x + (i * plot_w) / 12;
        surf.vline(tx, h - pad_b, h - pad_b + 5, OPTICAL_LINE);
    }

    // Live pitch trace (green when |cents| <= 12, vermilion when > 22, warm white in between)
    if history_midi.len() >= 2 {
        let n = history_midi.len();
        let live_x = plot_x + (plot_w as f32 * 0.88) as i32;
        let span_x = (live_x - plot_x).max(1) as f32;
        for i in 1..n {
            let (m0, _) = history_midi[i - 1];
            let (m1, c1) = history_midi[i];
            if m0 < 30.0 || m1 < 30.0 {
                continue;
            }
            let x0 = plot_x as f32 + ((i - 1) as f32 / (n - 1) as f32) * span_x;
            let x1 = plot_x as f32 + (i as f32 / (n - 1) as f32) * span_x;
            let y0 = midi_to_y(m0.clamp(midi_lo, midi_hi));
            let y1 = midi_to_y(m1.clamp(midi_lo, midi_hi));
            let col = if c1 <= 12.0 {
                FOREST_BRIGHT
            } else if c1 > 22.0 {
                VERMILION
            } else {
                OPTICAL_TEXT
            };
            surf.line_thick(x0, y0, x1, y1, 2.2, col);
        }
        // Current live cursor vertical line + dot
        if let Some(&(last_m, last_c)) = history_midi.last() {
            surf.vline(live_x, pad_t, h - pad_b, Rgb::hex(0x45413B));
            if last_m >= 30.0 {
                let ly = midi_to_y(last_m.clamp(midi_lo, midi_hi));
                let col = if last_c <= 12.0 {
                    FOREST_BRIGHT
                } else if last_c > 22.0 {
                    VERMILION
                } else {
                    OPTICAL_TEXT
                };
                surf.fill_circle(live_x as f32, ly, 4.5, col);
            }
        }
    }
}

/// 2. Synchronized 4-stem waveform bay (`Voix`, `Basse`, `Batterie`, `Autres`).
pub fn render_stems_bay(
    surf: &mut Surface,
    envelopes: [&[f32]; 4],
    chords: &[ChordMeasure],
    playhead_frac: f32,
) {
    let w = surf.w as i32;
    let h = surf.h as i32;
    surf.clear(OPTICAL_BG);

    let head_h = 26;
    surf.fill_rect(0, 0, w, head_h, Rgb::hex(0x191816));
    surf.hline(0, w, head_h, Rgb::hex(0x2A2825));

    let active_bar = ((playhead_frac.clamp(0.0, 0.999)) * chords.len().max(1) as f32) as usize;
    let n_bars = chords.len().max(1);
    for (i, ch) in chords.iter().enumerate() {
        let x0 = (i * w as usize / n_bars) as i32;
        let x1 = ((i + 1) * w as usize / n_bars) as i32;
        if i == active_bar {
            surf.blend_rect(x0, 0, x1 - x0, head_h, VERMILION, 0.18);
            surf.fill_rect(x0, head_h - 2, x1 - x0, 2, VERMILION);
        }
        surf.vline(x0, 0, h, OPTICAL_GRID);
        let lbl = format!("{} {}", ch.bar_index, ch.symbol);
        surf.draw_text(
            x0 + 8,
            9,
            &lbl,
            if i == active_bar { OPTICAL_TEXT } else { OPTICAL_MUTED },
            1,
        );
    }

    let colors = [OPTICAL_TEXT, TEAL_BRIGHT, AMBER, SLATE];
    let lane_h = (h - head_h) / 4;

    for (ti, env) in envelopes.iter().enumerate() {
        let y0 = head_h + ti as i32 * lane_h;
        let mid = y0 + lane_h / 2;
        surf.hline(0, w, mid, Rgb::hex(0x1E1C19));
        if ti > 0 {
            surf.hline(0, w, y0, Rgb::hex(0x262421));
        }
        if !env.is_empty() {
            let step_px = 3;
            let cols = (w / step_px).max(1);
            for c in 0..cols {
                let idx = (c as usize * env.len()) / cols as usize;
                let amp = (env[idx.min(env.len() - 1)].clamp(0.02, 1.0) * (lane_h as f32 * 0.40))
                    as i32;
                let x = c * step_px + 1;
                surf.fill_rect(x, mid - amp, 2, (amp * 2).max(2), colors[ti]);
            }
        }
    }

    // Playhead starts cleanly below the bar-header row so it never slices chord labels
    let px = (playhead_frac.clamp(0.0, 1.0) * (w - 1) as f32).round() as i32;
    surf.fill_rect(px - 1, head_h, 2, (h - head_h).max(1), VERMILION);
    for dy in 0..5 {
        let half = 4 - dy;
        surf.hline(px - half, px + half, head_h + dy, VERMILION);
    }
}

/// 3. A–B Practice Looper waveform bay with tinted loop window and vermilion A/B brackets.
pub fn render_ab_looper(
    surf: &mut Surface,
    envelope: &[f32],
    a_frac: f32,
    b_frac: f32,
    playhead_frac: f32,
) {
    let w = surf.w as i32;
    let h = surf.h as i32;
    surf.clear(OPTICAL_BG);

    let pad_t = 24;
    let pad_b = 18;
    let mid = pad_t + (h - pad_t - pad_b) / 2;
    surf.hline(0, w, mid, Rgb::hex(0x282622));
    surf.hline_dashed(0, w, mid - (h / 4), 3, 4, OPTICAL_GRID);
    surf.hline_dashed(0, w, mid + (h / 4), 3, 4, OPTICAL_GRID);

    let xa = (a_frac.clamp(0.0, 0.98) * w as f32).round() as i32;
    let xb = (b_frac.clamp(0.02, 1.0) * w as f32).round() as i32;
    surf.blend_rect(xa, pad_t, (xb - xa).max(2), h - pad_t - pad_b, VERMILION, 0.13);

    if !envelope.is_empty() {
        let step_px = 3;
        let cols = (w / step_px).max(1);
        for c in 0..cols {
            let x = c * step_px + 1;
            let idx = (c as usize * envelope.len()) / cols as usize;
            let amp = (envelope[idx.min(envelope.len() - 1)].clamp(0.02, 1.0)
                * ((h - pad_t - pad_b) as f32 * 0.42)) as i32;
            let col = if x >= xa && x <= xb {
                OPTICAL_TEXT
            } else {
                Rgb::hex(0x5B5750)
            };
            surf.fill_rect(x, mid - amp, 2, (amp * 2).max(2), col);
        }
    }

    // A & B brackets
    for (x, lbl) in [(xa, "A"), (xb, "B")] {
        surf.fill_rect(x - 1, pad_t - 4, 2, h - pad_t - pad_b + 8, VERMILION);
        surf.fill_round_rect(x - 10, 3, 20, 17, 4, VERMILION);
        surf.draw_text_centered(x, 8, lbl, PAPER_WHITE, 1);
    }

    // White playhead
    let px = (playhead_frac.clamp(0.0, 1.0) * (w - 1) as f32).round() as i32;
    surf.vline(px, pad_t, h - pad_b, PAPER_WHITE);
    for dy in 0..5 {
        surf.hline(px - (4 - dy), px + (4 - dy), pad_t + dy, PAPER_WHITE);
    }
}

/// 4. Optical semicircular chromatic tuner scale (-50 .. +50 cents) with outer labels.
pub fn render_tuner_arc(surf: &mut Surface, cents_off: f32, active: bool) {
    let w = surf.w as f32;
    let h = surf.h as f32;
    surf.clear(OPTICAL_BG_ALT);

    let cx = w * 0.5;
    let cy = h - 10.0;
    let r = (w * 0.34).min(h - 32.0).max(40.0);

    let polar = |deg: f32, rad: f32| -> (f32, f32) {
        let a = (deg - 90.0).to_radians();
        (cx + a.cos() * rad, cy + a.sin() * rad)
    };

    // Base arc
    for i in 0..=110 {
        let d = -55.0 + i as f32;
        let (x, y) = polar(d, r);
        let col = if d.abs() <= 6.0 {
            FOREST_DARK
        } else {
            Rgb::hex(0x2E2B27)
        };
        surf.fill_circle(x, y, if d.abs() <= 6.0 { 2.0 } else { 1.0 }, col);
    }

    // Ticks & outer labels (so needle never overlaps text!)
    for c in (-50..=50).step_by(5) {
        let deg = (c as f32 / 50.0) * 55.0;
        let major = c % 25 == 0;
        let inner = if major {
            r - 12.0
        } else if c % 10 == 0 {
            r - 8.0
        } else {
            r - 4.0
        };
        let (x0, y0) = polar(deg, inner);
        let (x1, y1) = polar(deg, r + 2.0);
        let col = if c == 0 {
            FOREST_BRIGHT
        } else if major {
            OPTICAL_MUTED
        } else {
            Rgb::hex(0x45413B)
        };
        surf.line_thick(x0, y0, x1, y1, if c == 0 { 2.0 } else { 1.2 }, col);
        if major {
            let (lx, ly) = polar(deg, r + 15.0);
            let txt = match c {
                0 => "0",
                -50 => "-50",
                -25 => "-25",
                25 => "+25",
                _ => "+50",
            };
            surf.draw_text_centered(lx.round() as i32, (ly - 3.0).round() as i32, txt, col, 1);
        }
    }

    // Needle
    let clamped = cents_off.clamp(-50.0, 50.0);
    let deg = (clamped / 50.0) * 55.0;
    let ncol = if !active {
        Rgb::hex(0x5B5750)
    } else if clamped.abs() <= 8.0 {
        FOREST_BRIGHT
    } else if clamped.abs() > 22.0 {
        VERMILION
    } else {
        OPTICAL_TEXT
    };
    let (nx, ny) = polar(deg, r - 4.0);
    surf.line_thick(cx, cy, nx, ny, 2.2, ncol);
    surf.fill_circle(cx, cy, 4.5, ncol);
}

/// 5. Exact logarithmic RTA / FFT analyzer (20 Hz .. 20 kHz, 0 .. -90 dB).
pub fn render_rta(
    surf: &mut Surface,
    live_db: &[f32; RTA_BINS],
    peak_db: &[f32; RTA_BINS],
    cursor_freq_hz: f32,
) {
    render_rta_with_snaps(surf, live_db, peak_db, None, None, cursor_freq_hz);
}

/// 5b. Logarithmic RTA / FFT analyzer with optional reference snapshots A (amber) and B (slate).
pub fn render_rta_with_snaps(
    surf: &mut Surface,
    live_db: &[f32; RTA_BINS],
    peak_db: &[f32; RTA_BINS],
    snap_a: Option<&[f32; RTA_BINS]>,
    snap_b: Option<&[f32; RTA_BINS]>,
    cursor_freq_hz: f32,
) {
    let w = surf.w as i32;
    let h = surf.h as i32;
    surf.clear(OPTICAL_BG);

    let pad_l = 42;
    let pad_r = 16;
    let pad_t = 14;
    let pad_b = 24;
    let pw = (w - pad_l - pad_r).max(20) as f32;
    let ph = (h - pad_t - pad_b).max(20) as f32;

    let fx = |f: f32| -> f32 { pad_l as f32 + ((f.max(20.0) / 20.0).log10() / 3.0) * pw };
    let dy = |db: f32| -> f32 { pad_t as f32 + ((0.0 - db.clamp(-90.0, 0.0)) / 90.0) * ph };

    // dB horizontal lines
    for db in [0, -12, -24, -36, -48, -60, -72, -90] {
        let y = dy(db as f32).round() as i32;
        surf.hline(pad_l, w - pad_r, y, if db == 0 { OPTICAL_LINE } else { OPTICAL_GRID });
        let lbl = if db == 0 { "0".to_string() } else { format!("{db}") };
        surf.draw_text_right(pad_l - 7, y - 3, &lbl, OPTICAL_MUTED, 1);
    }

    // Frequency vertical log lines
    let freqs: &[(f32, &str)] = &[
        (20.0, "20"),
        (50.0, "50"),
        (100.0, "100"),
        (250.0, "250"),
        (500.0, "500"),
        (1000.0, "1k"),
        (2000.0, "2k"),
        (5000.0, "5k"),
        (10000.0, "10k"),
        (20000.0, "20k"),
    ];
    for &(f, lbl) in freqs {
        let x = fx(f).round() as i32;
        surf.vline(x, pad_t, h - pad_b, OPTICAL_GRID);
        surf.draw_text_centered(x, h - pad_b + 7, lbl, OPTICAL_MUTED, 1);
    }

    // Optional reference snapshots A / B behind live curve
    for (snap, col) in [(snap_b, SLATE), (snap_a, AMBER)] {
        if let Some(curve) = snap {
            for i in 1..RTA_BINS {
                let f0 = 20.0 * 1000.0_f32.powf((i - 1) as f32 / (RTA_BINS - 1) as f32);
                let f1 = 20.0 * 1000.0_f32.powf(i as f32 / (RTA_BINS - 1) as f32);
                surf.line_thick(fx(f0), dy(curve[i - 1]), fx(f1), dy(curve[i]), 1.1, col);
            }
        }
    }

    // Translucent fill under live curve + stroke live + stroke peak hold
    let bot_y = h - pad_b;
    for i in 1..RTA_BINS {
        let f0 = 20.0 * 1000.0_f32.powf((i - 1) as f32 / (RTA_BINS - 1) as f32);
        let f1 = 20.0 * 1000.0_f32.powf(i as f32 / (RTA_BINS - 1) as f32);
        let x0 = fx(f0);
        let x1 = fx(f1);
        let y0 = dy(live_db[i - 1]);
        let y1 = dy(live_db[i]);

        // Vertical fill slice
        let ix0 = x0.round() as i32;
        let ix1 = x1.round() as i32;
        for x in ix0..=ix1 {
            let t = if ix1 > ix0 { (x - ix0) as f32 / (ix1 - ix0) as f32 } else { 0.0 };
            let yy = (y0 + (y1 - y0) * t).round() as i32;
            for y in yy..bot_y {
                surf.blend_px(x, y, TEAL_BRIGHT, 0.13);
            }
        }
        surf.line_thick(x0, y0, x1, y1, 1.9, TEAL_BRIGHT);
        surf.line_thick(x0, dy(peak_db[i - 1]), x1, dy(peak_db[i]), 1.15, VERMILION);
    }

    // Cursor crosshair dead-center on live curve
    let cf = cursor_freq_hz.clamp(20.0, 20_000.0);
    let idx = (((cf / 20.0).log10() / 3.0) * (RTA_BINS - 1) as f32).round() as usize;
    let cdb = live_db[idx.min(RTA_BINS - 1)];
    let cx = fx(cf).round() as i32;
    let cy = dy(cdb);
    surf.vline_dashed(cx, pad_t, bot_y, 3, 3, Rgb::hex(0x57524A));
    surf.fill_circle(cx as f32, cy, 4.0, TEAL_BRIGHT);

    let f_lbl = if cf >= 1000.0 {
        format!("{:.1}kHz {:.1}dB", cf / 1000.0, cdb)
    } else {
        format!("{:.0}Hz {:.1}dB", cf, cdb)
    };
    let box_w = (f_lbl.len() as i32 * 6) + 12;
    let bx = if cx + 10 + box_w < w - pad_r { cx + 10 } else { cx - 10 - box_w };
    let by = (cy as i32 - 11).clamp(pad_t, bot_y - 22);
    surf.fill_round_rect(bx, by, box_w, 20, 4, Rgb::hex(0x1F1D1A));
    surf.stroke_rect(bx, by, box_w, 20, Rgb::hex(0x3B3732));
    surf.draw_text(bx + 6, by + 6, &f_lbl, OPTICAL_TEXT, 1);
}

/// 6. Calibrated vertical stereo True-Peak (dBTP) bar meters with -1.0 dBTP dashed ceiling.
pub fn render_true_peak_meters(surf: &mut Surface, level_l: f32, level_r: f32, hold_l: f32, hold_r: f32) {
    let w = surf.w as i32;
    let h = surf.h as i32;
    surf.clear(OPTICAL_BG_ALT);

    let top = 12;
    let bot = h - 22;
    let mh = (bot - top).max(20) as f32;

    let db_to_y = |db: f32| -> i32 {
        let d = db.clamp(-48.0, 0.0);
        let frac = if d >= -12.0 {
            ((0.0 - d) / 12.0) * 0.42
        } else if d >= -24.0 {
            0.42 + ((-12.0 - d) / 12.0) * 0.25
        } else {
            0.67 + ((-24.0 - d) / 24.0) * 0.33
        };
        (top as f32 + frac * mh).round() as i32
    };

    let bw = 20.min((w - 50) / 2).max(12);
    let xl = 28;
    let xr = xl + bw + 10;

    for (x, lvl, hold, lbl) in [(xl, level_l, hold_l, "L"), (xr, level_r, hold_r, "R")] {
        surf.fill_round_rect(x, top, bw, bot - top, 3, Rgb::hex(0x1B1A17));
        surf.stroke_rect(x, top, bw, bot - top, Rgb::hex(0x2B2825));
        let mut y = bot - 5;
        while y >= top + 2 {
            let frac = ((y + 2 - top) as f32 / mh).clamp(0.0, 1.0);
            let seg_db = if frac <= 0.42 {
                -(frac / 0.42) * 12.0
            } else if frac <= 0.67 {
                -12.0 - ((frac - 0.42) / 0.25) * 12.0
            } else {
                -24.0 - ((frac - 0.67) / 0.33) * 24.0
            };
            if seg_db <= lvl {
                let col = if seg_db > -1.0 {
                    VERMILION
                } else if seg_db > -6.0 {
                    AMBER
                } else {
                    Rgb::hex(0x2E9B6E)
                };
                surf.fill_rect(x + 2, y, bw - 4, 4, col);
            }
            y -= 6;
        }
        let hy = db_to_y(hold);
        surf.fill_rect(x + 1, hy - 1, bw - 2, 2, OPTICAL_TEXT);
        surf.draw_text_centered(x + bw / 2, bot + 7, lbl, OPTICAL_MUTED, 1);
    }

    // Scale labels: 0/-6/-12/-24/-48 on left, -1 cleanly on right aligned with dashed ceiling
    for db in [0, -6, -12, -24, -48] {
        let y = db_to_y(db as f32);
        surf.hline(xl - 5, xl - 2, y, Rgb::hex(0x524E47));
        let lbl = if db == 0 { "0".to_string() } else { format!("{db}") };
        surf.draw_text_right(xl - 7, y - 3, &lbl, OPTICAL_MUTED, 1);
    }
    let y1 = db_to_y(-1.0);
    surf.hline_dashed(xl - 2, xr + bw + 3, y1, 3, 2, VERMILION);
    surf.draw_text(xr + bw + 6, y1 - 3, "-1", Rgb::hex(0xE57A52), 1);
}

/// 7. Exact 6-string guitar chord diagram (`x-2-4-2-3-2` for `Bm7`, barre pills & finger dots).
pub fn render_guitar_chord(surf: &mut Surface, v: &GuitarVoicing) {
    surf.clear(PAPER_WHITE);
    let x0 = if v.base_fret >= 10 { 36 } else { 28 };
    let y0 = 22;
    let sw = 16;
    let fh = 22;

    if v.base_fret > 1 {
        surf.draw_text_right(x0 - 8, y0 + fh / 2 - 3, &format!("{}e", v.base_fret), Rgb::hex(0x6B665E), 1);
    }

    // Horizontal frets (thick dark nut ONLY when base_fret <= 1)
    let has_nut = v.base_fret <= 1;
    for f in 0..=4 {
        let y = y0 + f * fh;
        let thick = if f == 0 && has_nut { 3 } else { 1 };
        let col = if f == 0 && has_nut { INK_DARK } else { Rgb::hex(0xC9C4BA) };
        surf.fill_rect(x0, y, 5 * sw + 1, thick, col);
    }
    // Vertical strings 6..1
    for s in 0..6 {
        surf.vline(x0 + s * sw, y0, y0 + 4 * fh, OPTICAL_MUTED);
        let fr = v.frets[s as usize];
        if fr < 0 {
            surf.draw_text_centered(x0 + s * sw, y0 - 12, "x", OPTICAL_MUTED, 1);
        } else if fr == 0 {
            surf.fill_circle((x0 + s * sw) as f32, (y0 - 8) as f32, 3.0, OPTICAL_MUTED);
            surf.fill_circle((x0 + s * sw) as f32, (y0 - 8) as f32, 1.8, PAPER_WHITE);
        }
    }

    let base = v.base_fret.max(1) as i8;
    if let Some((bf, s_from, s_to)) = v.barre {
        let row = (bf as i8 - base).clamp(0, 3) as i32;
        let bx0 = x0 + s_from as i32 * sw - 7;
        let bx1 = x0 + s_to as i32 * sw + 7;
        let by = y0 + row * fh + fh / 2 - 7;
        surf.fill_round_rect(bx0, by, bx1 - bx0, 14, 7, INK_DARK);
    }

    for s in 0..6 {
        let fr = v.frets[s];
        if fr > 0 {
            let row = (fr - base).clamp(0, 3) as i32;
            let cx = (x0 + s as i32 * sw) as f32;
            let cy = (y0 + row * fh + fh / 2) as f32;
            let is_barre_dup = v
                .barre
                .map(|(bf, sf, st)| fr == bf as i8 && s >= sf && s <= st)
                .unwrap_or(false);
            if !is_barre_dup {
                let col = if v.fingers[s] == 2 { VERMILION } else { INK_DARK };
                surf.fill_circle(cx, cy, 7.0, col);
            }
            if v.fingers[s] > 0 && (!is_barre_dup || Some(s) == v.barre.map(|b| b.1)) {
                surf.draw_text_centered(
                    cx.round() as i32,
                    (cy - 3.5).round() as i32,
                    &v.fingers[s].to_string(),
                    PAPER_WHITE,
                    1,
                );
            }
        }
    }
}

/// 8. Exact 2-octave piano keyboard (`Do3..Si4`, MIDI 48..71) with strict 2+3 black-key grouping.
pub fn render_piano_keyboard(surf: &mut Surface, active_midi: &[u8]) {
    let w = surf.w as i32;
    let h = surf.h as i32;
    surf.clear(PAPER_WHITE);

    const WHITE_MIDI: [u8; 14] = [48, 50, 52, 53, 55, 57, 59, 60, 62, 64, 65, 67, 69, 71];
    const BLACK_AFTER: [(usize, u8); 10] = [
        (0, 49), (1, 51), (3, 54), (4, 56), (5, 58),
        (7, 61), (8, 63), (10, 66), (11, 68), (12, 70),
    ];

    let ww = (w as f32 / 14.0).floor().max(10.0) as i32;
    let x_off = (w - ww * 14) / 2;
    let wh = (h - 4).max(40);
    let bw = (ww as f32 * 0.60).round() as i32;
    let bh = (wh as f32 * 0.60).round() as i32;

    for (i, &m) in WHITE_MIDI.iter().enumerate() {
        let act = active_midi.contains(&m);
        let x = x_off + i as i32 * ww;
        surf.fill_round_rect(x, 2, ww - 1, wh, 3, if act { VERMILION_SOFT } else { PAPER_WHITE });
        surf.stroke_rect(x, 2, ww, wh, if act { VERMILION } else { Rgb::hex(0xCFCAC0) });
        if act {
            surf.fill_circle((x + ww / 2) as f32, (wh - 14) as f32, 4.5, VERMILION);
        } else if m == 48 || m == 60 {
            surf.draw_text_centered(x + ww / 2, wh - 12, if m == 48 { "Do3" } else { "Do4" }, OPTICAL_MUTED, 1);
        }
    }

    for &(idx, m) in &BLACK_AFTER {
        let act = active_midi.contains(&m);
        let x = x_off + (idx as i32 + 1) * ww - bw / 2;
        surf.fill_round_rect(x, 2, bw, bh, 2, if act { VERMILION } else { Rgb::hex(0x1F1E1C) });
        if act {
            surf.fill_circle((x + bw / 2) as f32, (bh - 9) as f32, 2.8, PAPER_WHITE);
        }
    }
}

/// 9. Exact 12-sector geometric Circle of Fifths wheel with major/minor rings.
pub fn render_circle_of_fifths(surf: &mut Surface, selected_idx: usize, dark: bool) {
    let bg = if dark { Rgb::hex(0x24221F) } else { PAPER_WHITE };
    let border = if dark { Rgb::hex(0x3D3A34) } else { PAPER_BORDER };
    let neutral_out = if dark { Rgb::hex(0x1E1D1A) } else { PAPER_SUBTLE };
    let neutral_in = if dark { Rgb::hex(0x282622) } else { Rgb::hex(0xF3F0E8) };
    let text_main = if dark { OPTICAL_TEXT } else { INK_DARK };
    let text_sub = OPTICAL_MUTED;
    surf.clear(bg);

    let cx = surf.w as f32 * 0.5;
    let cy = surf.h as f32 * 0.5;
    let r_out = cx.min(cy) - 4.0;
    let r_mid = r_out * 0.65;
    let r_in = r_out * 0.31;

    let sel = selected_idx % 12;
    let n1 = (sel + 11) % 12;
    let n2 = (sel + 1) % 12;

    let sw = surf.w;
    let sh = surf.h;
    let sl = surf.buf.make_mut_slice();
    for y in 0..sh as i32 {
        for x in 0..sw as i32 {
            let dx = x as f32 - cx;
            let dy = y as f32 - cy;
            let dist = (dx * dx + dy * dy).sqrt();
            if dist > r_out + 0.5 || dist < r_in - 0.5 {
                continue;
            }
            let mut deg = dy.atan2(dx).to_degrees() + 90.0;
            if deg < 0.0 {
                deg += 360.0;
            }
            let sector = (((deg + 15.0) % 360.0) / 30.0).floor() as usize % 12;
            let edge_r = (dist - r_out).abs() < 1.0
                || (dist - r_mid).abs() < 0.9
                || (dist - r_in).abs() < 1.0;
            let mod_ang = (deg + 15.0) % 30.0;
            let edge_a = (mod_ang.min(30.0 - mod_ang).to_radians() * dist) < 0.65;

            let col = if edge_r || edge_a {
                border
            } else if dist >= r_mid {
                if sector == sel {
                    VERMILION
                } else if sector == n1 || sector == n2 {
                    if dark { Rgb::hex(0x3D251D) } else { Rgb::hex(0xFDEEE8) }
                } else {
                    neutral_out
                }
            } else if sector == sel {
                if dark { Rgb::hex(0x522B1E) } else { Rgb::hex(0xF6DDD3) }
            } else {
                neutral_in
            };
            set_px_raw(sl, sw, sh, x, y, col);
        }
    }

    for k in &CIRCLE_OF_FIFTHS {
        let ang = (k.index as f32 * 30.0 - 90.0).to_radians();
        let rm = (r_out + r_mid) * 0.5;
        let rn = (r_mid + r_in) * 0.51;
        let mx = (cx + ang.cos() * rm).round() as i32;
        let my = (cy + ang.sin() * rm).round() as i32;
        let nx = (cx + ang.cos() * rn).round() as i32;
        let ny = (cy + ang.sin() * rn).round() as i32;
        let mcol = if k.index == sel { PAPER_WHITE } else { text_main };
        let ncol = if k.index == sel {
            if dark { OPTICAL_TEXT } else { Rgb::hex(0xB43F15) }
        } else {
            text_sub
        };
        surf.draw_text_centered(mx, my - 3, k.major_fr, mcol, 1);
        let short_m = match k.minor_fr {
            "sol#m" => "g#m",
            "ré#m" => "d#m",
            "sibm" => "bbm",
            "fa#m" => "f#m",
            "do#m" => "c#m",
            other => other,
        };
        surf.draw_text_centered(nx, ny - 3, short_m, ncol, 1);
    }

    let ck = &CIRCLE_OF_FIFTHS[sel];
    surf.draw_text_centered(cx.round() as i32, cy.round() as i32 - 8, ck.major_fr, text_main, 1);
    surf.draw_text_centered(cx.round() as i32, cy.round() as i32 + 3, ck.signature, OPTICAL_MUTED, 1);
}

/// 10. Stereo phase correlation (`-1 .. +1`) and L/R balance bar inside dark optical bay.
pub fn render_phase_correlator(surf: &mut Surface, corr: f32, balance: f32) {
    let w = surf.w as i32;
    let h = surf.h as i32;
    surf.clear(OPTICAL_BG);

    let pad_x = 28;
    let bw = (w - pad_x * 2).max(40);
    let bar_y = 28;
    let bar_h = 22;

    // Correlation bar zones: [-1..0] vermilion, [0..+0.3] amber, [+0.3..+1] forest
    let mid_x = pad_x + bw / 2;
    let amb_x = pad_x + ((bw as f32) * 0.65).round() as i32;
    surf.fill_rect(pad_x, bar_y, mid_x - pad_x, bar_h, Rgb::hex(0x361C14));
    surf.fill_rect(mid_x, bar_y, amb_x - mid_x, bar_h, Rgb::hex(0x362814));
    surf.fill_rect(amb_x, bar_y, pad_x + bw - amb_x, bar_h, Rgb::hex(0x162E23));
    surf.stroke_rect(pad_x, bar_y, bw, bar_h, OPTICAL_LINE);

    // Labels
    surf.draw_text(pad_x, 12, "Correlation de phase (L/R)", OPTICAL_MUTED, 1);
    surf.draw_text(pad_x, bar_y + bar_h + 6, "-1.0", Rgb::hex(0xE57A52), 1);
    surf.draw_text_centered(mid_x, bar_y + bar_h + 6, "0", OPTICAL_MUTED, 1);
    surf.draw_text_right(pad_x + bw, bar_y + bar_h + 6, "+1.0", FOREST_BRIGHT, 1);

    // Center tick
    surf.vline(mid_x, bar_y, bar_y + bar_h - 1, Rgb::hex(0x524E47));

    // Active indicator needle
    let c = corr.clamp(-1.0, 1.0);
    let ix = pad_x + (((c + 1.0) * 0.5) * bw as f32).round() as i32;
    let ic = if c < 0.0 {
        VERMILION
    } else if c < 0.3 {
        AMBER
    } else {
        FOREST_BRIGHT
    };
    surf.fill_rect(ix - 3, bar_y - 3, 6, bar_h + 6, ic);

    // Balance L / C / R bar below
    let by = (h - 32).max(bar_y + bar_h + 26);
    let bh = 12;
    surf.fill_rect(pad_x, by, bw, bh, Rgb::hex(0x1C1A18));
    surf.stroke_rect(pad_x, by, bw, bh, OPTICAL_LINE);
    surf.vline(mid_x, by, by + bh - 1, Rgb::hex(0x524E47));
    let bx = pad_x + (((balance.clamp(-1.0, 1.0) + 1.0) * 0.5) * bw as f32).round() as i32;
    let (f0, f1) = if bx >= mid_x { (mid_x, bx) } else { (bx, mid_x) };
    surf.fill_rect(f0, by + 2, (f1 - f0).max(2), bh - 4, TEAL_BRIGHT);
    surf.draw_text(pad_x, by - 12, "Equilibre L", OPTICAL_MUTED, 1);
    surf.draw_text_right(pad_x + bw, by - 12, "R", OPTICAL_MUTED, 1);
}

/// Exact hit-testing matching `render_piano_keyboard` (2 octaves Do3..Si4, MIDI 48..71).
pub fn piano_hit_test_midi(norm_x: f32, norm_y: f32) -> u8 {
    const WHITE_MIDI: [u8; 14] = [48, 50, 52, 53, 55, 57, 59, 60, 62, 64, 65, 67, 69, 71];
    const BLACK_AFTER: [(usize, u8); 10] = [
        (0, 49), (1, 51), (3, 54), (4, 56), (5, 58),
        (7, 61), (8, 63), (10, 66), (11, 68), (12, 70),
    ];
    let nx = norm_x.clamp(0.0, 0.9999);
    let ny = norm_y.clamp(0.0, 1.0);
    if ny <= 0.60 {
        let kx = nx * 14.0;
        for &(idx, m) in &BLACK_AFTER {
            let center = (idx + 1) as f32;
            if (kx - center).abs() <= 0.31 {
                return m;
            }
        }
    }
    let wi = ((nx * 14.0).floor() as usize).min(13);
    WHITE_MIDI[wi]
}

/// Exact sector hit-testing matching `render_circle_of_fifths` (`0..11`).
pub fn cof_hit_test_index(norm_x: f32, norm_y: f32) -> Option<usize> {
    let dx = norm_x - 0.5;
    let dy = norm_y - 0.5;
    let dist = (dx * dx + dy * dy).sqrt();
    if !(0.15..=0.49).contains(&dist) {
        return None;
    }
    let mut deg = dy.atan2(dx).to_degrees() + 90.0;
    if deg < 0.0 {
        deg += 360.0;
    }
    Some((((deg + 15.0) % 360.0) / 30.0).floor() as usize % 12)
}

/// 11. 12-fret horizontal guitar fretboard showing all scale tones (standard tuning E2-A2-D3-G3-B3-E4).
pub fn render_guitar_fretboard_scale(surf: &mut Surface, root_pc: usize, scale_semis: &[i32]) {
    let w = surf.w as i32;
    let h = surf.h as i32;
    surf.clear(PAPER_WHITE);

    let x0 = 26;
    let y0 = 16;
    let fw = ((w - x0 - 12) as f32 / 12.0).max(16.0);
    let sh = ((h - y0 - 20) as f32 / 5.0).max(12.0);
    let r_pc = (root_pc % 12) as i32;
    let in_scale: Vec<i32> = scale_semis.iter().map(|&s| (r_pc + s).rem_euclid(12)).collect();

    // Open-string pitch classes (top=high e4, bottom=low E2)
    let open_pcs = [4_i32, 11, 7, 2, 9, 4];
    let str_lbls = ["e", "B", "G", "D", "A", "E"];

    // Fret inlays (3, 5, 7, 9, 12)
    let mid_y = y0 as f32 + sh * 2.5;
    for fr in [3, 5, 7, 9] {
        let fx = x0 as f32 + (fr as f32 - 0.5) * fw;
        surf.fill_circle(fx, mid_y, 3.0, Rgb::hex(0xE6E2DA));
    }
    let f12x = x0 as f32 + 11.5 * fw;
    surf.fill_circle(f12x, y0 as f32 + sh * 1.5, 3.0, Rgb::hex(0xE6E2DA));
    surf.fill_circle(f12x, y0 as f32 + sh * 3.5, 3.0, Rgb::hex(0xE6E2DA));

    // Frets
    for f in 0..=12 {
        let x = (x0 as f32 + f as f32 * fw).round() as i32;
        surf.fill_rect(x, y0, if f == 0 { 3 } else { 1 }, (sh * 5.0).round() as i32 + 1, if f == 0 { INK_DARK } else { Rgb::hex(0xC9C4BA) });
        if matches!(f, 0 | 3 | 5 | 7 | 9 | 12) {
            let lx = if f == 0 { x } else { (x0 as f32 + (f as f32 - 0.5) * fw).round() as i32 };
            surf.draw_text_centered(lx, h - 12, &f.to_string(), OPTICAL_MUTED, 1);
        }
    }

    // Strings & scale dots
    for s in 0..6 {
        let y = (y0 as f32 + s as f32 * sh).round() as i32;
        surf.hline(x0, (x0 as f32 + 12.0 * fw).round() as i32, y, OPTICAL_MUTED);
        surf.draw_text_right(x0 - 12, y - 3, str_lbls[s], OPTICAL_MUTED, 1);
        for f in 0..=12 {
            let pc = (open_pcs[s] + f).rem_euclid(12);
            if !in_scale.contains(&pc) {
                continue;
            }
            let cx = if f == 0 {
                (x0 - 6) as f32
            } else {
                x0 as f32 + (f as f32 - 0.5) * fw
            };
            let is_root = pc == r_pc;
            surf.fill_circle(cx, y as f32, if f == 0 { 4.2 } else { 5.2 }, if is_root { VERMILION } else { INK_DARK });
        }
    }
}

/// 12. Vocal timbre log spectrum (`80 Hz .. 6 kHz`) highlighting `2.5–3.5 kHz` singer's formant band.
pub fn render_vocal_spectrum(surf: &mut Surface, bins_96: &[f32; 96], f0_hz: Option<f32>) {
    let w = surf.w as i32;
    let h = surf.h as i32;
    surf.clear(OPTICAL_BG);

    let pad_l = 40;
    let pad_r = 16;
    let pad_t = 24;
    let pad_b = 22;
    let pw = (w - pad_l - pad_r).max(20) as f32;
    let ph = (h - pad_t - pad_b).max(20) as f32;
    let f_min = 80.0_f32;
    let f_max = 6000.0_f32;
    let fx = |f: f32| -> f32 { pad_l as f32 + ((f.clamp(f_min, f_max) / f_min).ln() / (f_max / f_min).ln()) * pw };
    let dy = |db: f32| -> f32 { pad_t as f32 + ((0.0 - db.clamp(-80.0, 0.0)) / 80.0) * ph };

    // Highlight singer's formant band (2.5 kHz .. 3.5 kHz)
    let x_sf0 = fx(2500.0).round() as i32;
    let x_sf1 = fx(3500.0).round() as i32;
    surf.blend_rect(x_sf0, pad_t, (x_sf1 - x_sf0).max(4), (ph).round() as i32, AMBER, 0.14);
    surf.draw_text_centered((x_sf0 + x_sf1) / 2, pad_t + 3, "Formant", AMBER, 1);

    for db in [0, -20, -40, -60, -80] {
        let y = dy(db as f32).round() as i32;
        surf.hline(pad_l, w - pad_r, y, if db == 0 { OPTICAL_LINE } else { OPTICAL_GRID });
        surf.draw_text_right(pad_l - 6, y - 3, &format!("{db}"), OPTICAL_MUTED, 1);
    }
    for (f, lbl) in [(100.0, "100"), (250.0, "250"), (500.0, "500"), (1000.0, "1k"), (2000.0, "2k"), (3000.0, "3k"), (6000.0, "6k")] {
        let x = fx(f).round() as i32;
        surf.vline(x, pad_t, h - pad_b, OPTICAL_GRID);
        surf.draw_text_centered(x, h - pad_b + 6, lbl, OPTICAL_MUTED, 1);
    }

    if let Some(f0) = f0_hz {
        if (f_min..=f_max).contains(&f0) {
            let x = fx(f0).round() as i32;
            surf.vline_dashed(x, pad_t, h - pad_b, 3, 3, FOREST_BRIGHT);
            surf.draw_text(x + 4, pad_t + 3, "f0", FOREST_BRIGHT, 1);
        }
    }

    let bot_y = h - pad_b;
    for i in 1..bins_96.len() {
        let x0 = pad_l as f32 + ((i - 1) as f32 / (bins_96.len() - 1) as f32) * pw;
        let x1 = pad_l as f32 + (i as f32 / (bins_96.len() - 1) as f32) * pw;
        let y0 = dy(bins_96[i - 1]);
        let y1 = dy(bins_96[i]);
        let ix = x1.round() as i32;
        let yy = y1.round() as i32;
        for y in yy..bot_y {
            surf.blend_px(ix, y, TEAL_BRIGHT, 0.16);
        }
        surf.line_thick(x0, y0, x1, y1, 2.0, TEAL_BRIGHT);
    }
    surf.draw_text(pad_l, 4, "Spectre vocal (80 Hz - 6 kHz)", OPTICAL_TEXT, 1);
}

/// 13. Stereo Lissajous M/S vectorscope / goniometer.
pub fn render_goniometer(surf: &mut Surface, left: &[f32], right: &[f32]) {
    let w = surf.w as i32;
    let h = surf.h as i32;
    surf.clear(OPTICAL_BG);

    let cx = w as f32 * 0.5;
    let cy = h as f32 * 0.5;
    let rad = (cx.min(cy) - 18.0).max(20.0);

    // Subtle M/S diamond and crosshair axes
    surf.vline(cx.round() as i32, (cy - rad).round() as i32, (cy + rad).round() as i32, OPTICAL_GRID);
    surf.hline((cx - rad).round() as i32, (cx + rad).round() as i32, cy.round() as i32, OPTICAL_GRID);
    let diag = rad * 0.7071;
    surf.line_thick(cx - diag, cy + diag, cx + diag, cy - diag, 1.0, OPTICAL_LINE);
    surf.line_thick(cx - diag, cy - diag, cx + diag, cy + diag, 1.0, OPTICAL_LINE);

    surf.draw_text_centered(cx.round() as i32, (cy - rad - 11.0).round() as i32, "M", OPTICAL_MUTED, 1);
    surf.draw_text((cx - rad - 9.0).round() as i32, (cy - 3.0).round() as i32, "-S", OPTICAL_MUTED, 1);
    surf.draw_text((cx + rad + 3.0).round() as i32, (cy - 3.0).round() as i32, "+S", OPTICAL_MUTED, 1);
    surf.draw_text((cx - diag - 7.0).round() as i32, (cy - diag - 8.0).round() as i32, "L", OPTICAL_MUTED, 1);
    surf.draw_text((cx + diag + 2.0).round() as i32, (cy - diag - 8.0).round() as i32, "R", OPTICAL_MUTED, 1);

    let n = left.len().min(right.len());
    if n < 2 {
        return;
    }
    let step = (n / 360).max(1);
    let sw = surf.w;
    let sh = surf.h;
    let sl = surf.buf.make_mut_slice();
    for i in (0..n).step_by(step) {
        let l = left[i].clamp(-1.0, 1.0);
        let r = right[i].clamp(-1.0, 1.0);
        // Rotated 45 deg: M = (L + R) * 0.707 (up), S = (R - L) * 0.707 (right)
        let s = (r - l) * 0.7071;
        let m = (l + r) * 0.7071;
        let px = (cx + s * rad).round() as i32;
        let py = (cy - m * rad).round() as i32;
        blend_px_raw(sl, sw, sh, px, py, TEAL_BRIGHT, 0.78);
        blend_px_raw(sl, sw, sh, px + 1, py, TEAL_BRIGHT, 0.35);
        blend_px_raw(sl, sw, sh, px, py + 1, TEAL_BRIGHT, 0.35);
    }
}
