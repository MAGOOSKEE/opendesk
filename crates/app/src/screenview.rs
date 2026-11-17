//! The virtual screen: draws the rows of a Media Display exactly the way the firmware does, pixel for pixel, so what
//! the window shows is what the deck's screen shows.
//!
//! * OLED (SSD1306, SH1106): every character is an 8x8 pixel cell holding a 5x7 glyph (one blank column on the left,
//!   five glyph columns, two blank columns on the right; the bottom pixel row stays blank). A bar is a row of
//!   `width * 8` pixels: the first and last pixel and every filled pixel are a tall stroke (rows 1 to 6), the rest
//!   are just the top and bottom edge (rows 1 and 6).
//! * HD44780 character LCD: every character is a 5x8 dot cell with a one dot gap. A bar is a run of the block
//!   character (custom character 0, all dots on) for the filled part and `-` for the rest.
//!
//! The font is read from the firmware's own `font.h`, so the two cannot drift apart. (A real HD44780 has its own
//! character ROM whose letters differ a little from this 5x7 design; the cell geometry is exact, the letter shapes on
//! an LCD are close.)

use crate::display::Row;
use std::sync::OnceLock;

/// What kind of screen to draw.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Style {
    Oled,
    Lcd,
}

/// Pixel states: 0 background, 1 an unlit dot (LCD only), 2 lit.
pub struct Frame {
    pub w: usize,
    pub h: usize,
    pub px: Vec<u8>,
}

/// The firmware font: 95 glyphs of five columns, bit 0 the top row.
fn font() -> &'static [u8] {
    static FONT: OnceLock<Vec<u8>> = OnceLock::new();
    FONT.get_or_init(|| {
        let src = include_str!("../../../firmware/promicro/font.h");
        let body = &src[src.find('{').unwrap_or(0) + 1..src.find("};").unwrap_or(src.len())];
        let mut out = Vec::new();
        for line in body.lines() {
            let code = line.split("//").next().unwrap_or("");
            for tok in code.split(',') {
                if let Some(h) = tok.trim().strip_prefix("0x") {
                    if let Ok(v) = u8::from_str_radix(h, 16) {
                        out.push(v);
                    }
                }
            }
        }
        out
    })
}

pub fn glyph(ch: u8) -> [u8; 5] {
    let i = if (0x20..=0x7E).contains(&ch) { (ch - 0x20) as usize } else { 0 };
    let f = font();
    let mut g = [0u8; 5];
    for (k, b) in g.iter_mut().enumerate() {
        *b = f.get(i * 5 + k).copied().unwrap_or(0);
    }
    g
}

/// The rows as an OLED draws them: `cols * 8` by `rows * 8` pixels.
pub fn oled_frame(rows: &[Row], cols: usize) -> Frame {
    let (w, h) = (cols * 8, rows.len() * 8);
    let mut px = vec![0u8; w * h];
    for (r, row) in rows.iter().enumerate() {
        match row {
            Row::Text(t) => {
                for (c, ch) in t.bytes().take(cols).enumerate() {
                    for (k, col) in glyph(ch).iter().enumerate() {
                        for y in 0..8 {
                            if col >> y & 1 == 1 {
                                px[(r * 8 + y) * w + c * 8 + 1 + k] = 2;
                            }
                        }
                    }
                }
            }
            Row::Bar(p) => {
                let total = cols * 8;
                let filled = total * (*p).min(100) as usize / 100;
                for x in 0..total {
                    let page: u8 = if x == 0 || x == total - 1 || x < filled { 0x7E } else { 0x42 };
                    for y in 0..8 {
                        if page >> y & 1 == 1 {
                            px[(r * 8 + y) * w + x] = 2;
                        }
                    }
                }
            }
        }
    }
    Frame { w, h, px }
}

/// The characters a bar becomes on an LCD: the block character (shown here as 0x00) and dashes.
pub fn lcd_bar_text(cols: usize, pct: u8) -> Vec<u8> {
    let filled = (cols * pct.min(100) as usize + 50) / 100;
    (0..cols).map(|k| if k < filled { 0x00 } else { b'-' }).collect()
}

/// Dots between the start of one character cell and the next, on an LCD.
pub const LCD_PITCH: (usize, usize) = (6, 9);

/// The rows as a character LCD shows them: 5x8 dot cells with a gap, and a one dot margin.
pub fn lcd_frame(rows: &[Row], cols: usize) -> Frame {
    let (w, h) = (1 + cols * LCD_PITCH.0, 1 + rows.len() * LCD_PITCH.1);
    let mut px = vec![0u8; w * h];
    for (r, row) in rows.iter().enumerate() {
        let chars: Vec<u8> = match row {
            Row::Text(t) => t.bytes().take(cols).collect(),
            Row::Bar(p) => lcd_bar_text(cols, *p),
        };
        for c in 0..cols {
            let (x0, y0) = (1 + c * LCD_PITCH.0, 1 + r * LCD_PITCH.1);
            let ch = chars.get(c).copied().unwrap_or(b' ');
            // Character 0 is the block: every dot on.
            let g = if ch == 0 { [0x7F; 5] } else { glyph(ch) };
            for (k, col) in g.iter().enumerate() {
                for y in 0..8 {
                    let lit = if ch == 0 { true } else { col >> y & 1 == 1 };
                    px[(y0 + y) * w + x0 + k] = if lit { 2 } else { 1 };
                }
            }
        }
    }
    Frame { w, h, px }
}

/// RGBA bytes of a frame in the colours of the screen type.
pub fn rgba(f: &Frame, style: Style) -> Vec<u8> {
    let (bg, unlit, lit): ([u8; 3], [u8; 3], [u8; 3]) = match style {
        Style::Oled => ([0, 0, 0], [0, 0, 0], [214, 236, 255]),
        Style::Lcd => ([166, 194, 58], [154, 182, 52], [26, 38, 6]),
    };
    let mut out = Vec::with_capacity(f.px.len() * 4);
    for p in &f.px {
        let c = match p {
            2 => lit,
            1 => unlit,
            _ => bg,
        };
        out.extend_from_slice(&[c[0], c[1], c[2], 255]);
    }
    out
}

/// The frame for these rows on this style of screen.
pub fn frame(rows: &[Row], cols: usize, style: Style) -> Frame {
    match style {
        Style::Oled => oled_frame(rows, cols),
        Style::Lcd => lcd_frame(rows, cols),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn at(f: &Frame, x: usize, y: usize) -> u8 {
        f.px[y * f.w + x]
    }

    #[test]
    fn the_font_is_the_firmwares() {
        assert_eq!(font().len(), 95 * 5);
        assert_eq!(glyph(b' '), [0; 5]);
        assert_eq!(glyph(b'A'), [0x7E, 0x11, 0x11, 0x11, 0x7E]);
        assert_eq!(glyph(b'0'), [0x3E, 0x51, 0x49, 0x45, 0x3E]);
        assert_eq!(glyph(0x7F), [0; 5], "anything else is a space");
    }

    #[test]
    fn an_oled_character_is_an_8x8_cell_with_a_5x7_glyph() {
        let f = oled_frame(&[Row::Text("A ".into())], 2);
        assert_eq!((f.w, f.h), (16, 8));
        // 'A' is 0x7E 0x11 0x11 0x11 0x7E: columns 1 to 5 of the cell, rows 0 to 6 from the top.
        for y in 0..8 {
            assert_eq!(at(&f, 0, y), 0, "blank column on the left");
            assert_eq!(at(&f, 6, y), 0);
            assert_eq!(at(&f, 7, y), 0);
        }
        assert_eq!(at(&f, 1, 0), 0, "0x7E has no top pixel");
        for y in 1..=6 {
            assert_eq!(at(&f, 1, y), 2, "left stroke of the A at row {y}");
            assert_eq!(at(&f, 5, y), 2);
        }
        assert_eq!(at(&f, 3, 4), 2, "the middle column 0x11 lights rows 0 and 4");
        // The bottom pixel row of a cell is always blank for text.
        assert!((0..16).all(|x| at(&f, x, 7) == 0));
    }

    #[test]
    fn an_oled_bar_follows_the_firmwares_pixel_pattern() {
        let f = oled_frame(&[Row::Bar(50)], 4);
        assert_eq!((f.w, f.h), (32, 8));
        // 32 pixels, 50 percent: the first 16 are tall strokes, the last is a tall stroke, the rest are edges only.
        for x in 0..32 {
            let tall = x < 16 || x == 31;
            let col: Vec<u8> = (0..8).map(|y| at(&f, x, y)).collect();
            let expect: Vec<u8> = (0..8).map(|y| if tall { u8::from((1..=6).contains(&y)) * 2 } else { u8::from(y == 1 || y == 6) * 2 }).collect();
            assert_eq!(col, expect, "pixel column {x}");
        }
        // Empty: only the two end strokes are tall.
        let e = oled_frame(&[Row::Bar(0)], 4);
        assert_eq!(at(&e, 0, 3), 2);
        assert_eq!(at(&e, 1, 3), 0);
        assert_eq!(at(&e, 31, 3), 2);
        assert_eq!(at(&e, 5, 1), 2);
    }

    #[test]
    fn an_lcd_cell_is_5x8_dots_with_a_gap() {
        let f = lcd_frame(&[Row::Text("A".into()), Row::Text("B".into())], 2);
        assert_eq!((f.w, f.h), (1 + 2 * 6, 1 + 2 * 9));
        // Cell (0,0) starts at (1,1); 'A' lights its left column from row 1 to 6.
        assert_eq!(at(&f, 1, 1 + 1), 2);
        assert_eq!(at(&f, 1, 1), 1, "an unlit dot is still visible");
        assert_eq!(at(&f, 1, 1 + 7), 1, "the cursor row stays unlit");
        // The gap between cells is background.
        assert_eq!(at(&f, 0, 5), 0);
        assert_eq!(at(&f, 6, 5), 0);
        assert_eq!(at(&f, 1, 9), 0);
        // The second row starts nine dots lower.
        assert_eq!(at(&f, 1, 1 + 9 + 1), 2);
    }

    #[test]
    fn an_lcd_bar_is_blocks_and_dashes() {
        assert_eq!(lcd_bar_text(10, 50), vec![0, 0, 0, 0, 0, b'-', b'-', b'-', b'-', b'-']);
        assert_eq!(lcd_bar_text(16, 100), vec![0; 16]);
        assert_eq!(lcd_bar_text(4, 0), vec![b'-'; 4]);
        // 12.5 percent of 16 cells rounds to 2, like the firmware's (w * pct + 50) / 100.
        assert_eq!(lcd_bar_text(16, 12).iter().filter(|c| **c == 0).count(), 2);
        let f = lcd_frame(&[Row::Bar(50)], 2);
        // The first cell is a solid block: every dot lit.
        assert!((0..8).all(|y| (0..5).all(|x| at(&f, 1 + x, 1 + y) == 2)));
    }

    #[test]
    fn colours_follow_the_screen_type() {
        let f = Frame { w: 3, h: 1, px: vec![0, 1, 2] };
        assert_eq!(rgba(&f, Style::Oled), vec![0, 0, 0, 255, 0, 0, 0, 255, 214, 236, 255, 255]);
        assert_eq!(&rgba(&f, Style::Lcd)[8..12], &[26, 38, 6, 255]);
    }
}
