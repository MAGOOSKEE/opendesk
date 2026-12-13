//! A printable sheet of key legends at true size, for relegendable keycaps: one label per key, to be printed at
//! 100 % and cut out. It is a web page so any computer can print it.

use crate::icons::{self, IconSpec};
use base64::engine::general_purpose::STANDARD as B64;
use base64::Engine;

/// The sizes of one key cap in millimetres, and the space between two caps on the deck (a double key spans it).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Cap {
    pub width: f32,
    pub height: f32,
    pub gap: f32,
}

impl Cap {
    /// From what was typed. Commas are accepted as decimal points.
    pub fn parse(width: &str, height: &str, gap: &str) -> Result<Cap, String> {
        let num = |s: &str, what: &str, low: f32, high: f32| -> Result<f32, String> {
            let v: f32 = s.trim().replace(',', ".").parse().map_err(|_| format!("{what} must be a number of millimetres."))?;
            if (low..=high).contains(&v) {
                Ok(v)
            } else {
                Err(format!("{what} must be between {low} and {high} mm."))
            }
        };
        Ok(Cap { width: num(width, "Key width", 5.0, 80.0)?, height: num(height, "Key height", 5.0, 80.0)?, gap: num(gap, "Gap", 0.0, 20.0)? })
    }

    /// The size of a key that is `w` by `h` caps.
    pub fn size(&self, w: u8, h: u8) -> (f32, f32) {
        let span = |one: f32, n: u8| one * n as f32 + self.gap * (n.saturating_sub(1)) as f32;
        (span(self.width, w.max(1)), span(self.height, h.max(1)))
    }
}

pub struct Label {
    /// Where it belongs, for example "Page 1, key 3". Printed under the label, outside the cut line.
    pub place: String,
    /// One or two lines.
    pub text: String,
    pub icon: Option<IconSpec>,
    pub w: u8,
    pub h: u8,
}

fn escape(s: &str) -> String {
    s.replace('&', "&amp;").replace('<', "&lt;").replace('>', "&gt;").replace('"', "&quot;")
}

fn hex(s: &str, fallback: &str) -> String {
    format!("#{}", if icons::valid_hex(s) { s } else { fallback })
}

/// The picture of an icon as inline SVG or an image, filled with `ink`.
fn picture(spec: &IconSpec, ink: &str, size: f32) -> Option<String> {
    if let Some(file) = spec.name.strip_prefix("file:") {
        if !icons::valid_user_name(file) {
            return None;
        }
        let bytes = std::fs::read(icons::user_dir()?.join(file)).ok()?;
        let mime = match file.rsplit('.').next()? {
            "svg" => "image/svg+xml",
            "jpg" | "jpeg" => "image/jpeg",
            "gif" => "image/gif",
            "bmp" => "image/bmp",
            _ => "image/png",
        };
        return Some(format!("<img style=\"width:{size:.2}mm;height:{size:.2}mm;object-fit:contain\" src=\"data:{mime};base64,{}\">", B64.encode(bytes)));
    }
    let data = icons::ICON_DATA.iter().find(|(n, _)| *n == spec.name)?.1;
    let svg = std::str::from_utf8(data).ok()?;
    let start = svg.find("<svg")?;
    Some(format!("<svg style=\"width:{size:.2}mm;height:{size:.2}mm\" fill=\"{ink}\"{}", &svg[start + 4..]))
}

/// The whole page. `colour` prints the key's own colours; without it everything is black on white.
pub fn page(labels: &[Label], cap: Cap, colour: bool) -> String {
    let mut body = String::new();
    for l in labels {
        let (w, h) = cap.size(l.w, l.h);
        let spec = l.icon.clone().unwrap_or_default();
        let (back, ink) = if !colour {
            ("#ffffff".to_string(), "#000000".to_string())
        } else if icons::valid_hex(&spec.bg) {
            (hex(&spec.bg, "1B1E24"), hex(&spec.fg, "FFFFFF"))
        } else {
            // A key without its own background: dark, so light icon colours stay visible.
            ("#1b1e24".to_string(), hex(&spec.fg, "FFFFFF"))
        };
        let back = if colour && icons::valid_hex(&spec.bg) && icons::valid_hex(&spec.bg2) {
            format!("linear-gradient(135deg,{back},{})", hex(&spec.bg2, "1B1E24"))
        } else {
            back
        };
        let short = w.min(h);
        let art = l.icon.as_ref().and_then(|s| picture(s, &ink, short * if l.text.is_empty() { 0.66 } else { 0.42 })).unwrap_or_default();
        // Small enough for the longest line to fit the width.
        let longest = l.text.lines().map(|x| x.chars().count()).max().unwrap_or(1).max(1);
        let font = (short * 0.15).min(w * 0.92 / (longest as f32 * 0.56));
        let text = l.text.lines().map(escape).collect::<Vec<_>>().join("<br>");
        body.push_str(&format!(
            "<figure><div class=\"cap\" style=\"width:{w:.2}mm;height:{h:.2}mm;background:{back};color:{ink}\">{art}<span style=\"font-size:{font:.2}mm\">{text}</span></div><figcaption>{}</figcaption></figure>\n",
            escape(&l.place)
        ));
    }
    format!(
        "<!DOCTYPE html>\n<html><head><meta charset=\"utf-8\"><title>OpenDesk keycaps</title><style>\n\
         @page{{margin:10mm}}body{{font-family:Lexend,Segoe UI,sans-serif;margin:10mm}}\n\
         *{{-webkit-print-color-adjust:exact;print-color-adjust:exact}}\n\
         main{{display:flex;flex-wrap:wrap;gap:4mm;align-items:flex-start}}figure{{margin:0;break-inside:avoid}}\n\
         .cap{{box-sizing:border-box;border:0.2mm solid #888;display:flex;flex-direction:column;align-items:center;justify-content:center;gap:0.6mm;overflow:hidden;text-align:center;line-height:1.15}}\n\
         figcaption{{font-size:2mm;color:#666;margin-top:0.5mm}}.ruler{{width:50mm;border-top:0.4mm solid #000;margin:0 0 6mm;font-size:3mm;padding-top:1mm}}\n\
         @media print{{.note{{display:none}}}}</style></head><body>\n\
         <p class=\"note\">Print at 100% (actual size), not \"fit to page\". Then check that the line below measures 50 mm.</p>\n\
         <div class=\"ruler\">50 mm</div>\n<main>\n{body}</main></body></html>\n"
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn sizes_are_read_and_double_keys_span_the_gap() {
        let cap = Cap::parse("14", "14,5", "4").unwrap();
        assert_eq!(cap.size(1, 1), (14.0, 14.5));
        assert_eq!(cap.size(2, 1), (32.0, 14.5));
        assert_eq!(cap.size(1, 2), (14.0, 33.0));
        assert!(Cap::parse("x", "14", "4").is_err());
        assert!(Cap::parse("14", "900", "4").is_err());
    }

    #[test]
    fn the_page_has_true_sizes_and_safe_text() {
        let labels = [Label { place: "Page 1, key 1".into(), text: "Keyboard:\n<b>".into(), icon: Some(IconSpec::new("keycap", "FFFFFF")), w: 2, h: 1 }];
        let html = page(&labels, Cap { width: 14.0, height: 14.0, gap: 4.0 }, false);
        assert!(html.contains("width:32.00mm;height:14.00mm"));
        assert!(html.contains("Keyboard:<br>&lt;b&gt;"));
        assert!(html.contains("<svg style=") && html.contains("fill=\"#000000\""));
        assert!(html.contains("50 mm"));
    }
}
