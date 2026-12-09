use serde::{Deserialize, Serialize};

#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
pub struct Color {
    pub r: u8,
    pub g: u8,
    pub b: u8,
    pub a: u8,
}

impl Color {
    pub const fn rgb(r: u8, g: u8, b: u8) -> Color {
        Color { r, g, b, a: 255 }
    }

    /// `self` mixed over `other`: `t` of the way from `other` to `self`, each channel rounded,
    /// and opaque. A `t` outside 0 to 1 is taken as the nearer end, and one that isn't a number as 0.
    pub fn mix(self, other: Color, t: f32) -> Color {
        let t = if t.is_nan() { 0.0 } else { t.clamp(0.0, 1.0) };
        let channel = |a: u8, b: u8| (b as f32 + (a as f32 - b as f32) * t).round() as u8;
        Color::rgb(channel(self.r, other.r), channel(self.g, other.g), channel(self.b, other.b))
    }

    /// Each channel `amount` of the way to white.
    fn lightened(self, amount: f32) -> Color {
        let channel = |c: u8| (c as f32 + (255.0 - c as f32) * amount).round() as u8;
        Color::rgb(channel(self.r), channel(self.g), channel(self.b))
    }

    /// Each channel `amount` of the way to black.
    fn darkened(self, amount: f32) -> Color {
        let channel = |c: u8| (c as f32 * (1.0 - amount)).round() as u8;
        Color::rgb(channel(self.r), channel(self.g), channel(self.b))
    }

    /// Relative luminance, as WCAG works it out: 0 for black, 1 for white.
    fn luminance(self) -> f32 {
        let linear = |c: u8| {
            let c = c as f32 / 255.0;
            if c <= 0.03928 { c / 12.92 } else { ((c + 0.055) / 1.055).powf(2.4) }
        };
        0.2126 * linear(self.r) + 0.7152 * linear(self.g) + 0.0722 * linear(self.b)
    }

    /// Reads `#rgb`, `#rgba`, `#rrggbb`, `#rrggbbaa` or one of a few colour names.
    pub fn parse(text: &str) -> Option<Color> {
        let text = text.trim();
        if let Some(hex) = text.strip_prefix('#') {
            if !hex.is_ascii() {
                return None;
            }
            let digit = |s: &str| u8::from_str_radix(s, 16).ok();
            return match hex.len() {
                3 => {
                    let d = |i: usize| digit(&hex[i..=i]).map(|v| v * 17);
                    Some(Color::rgb(d(0)?, d(1)?, d(2)?))
                }
                4 => {
                    let d = |i: usize| digit(&hex[i..=i]).map(|v| v * 17);
                    Some(Color { r: d(0)?, g: d(1)?, b: d(2)?, a: d(3)? })
                }
                6 => Some(Color::rgb(digit(&hex[0..2])?, digit(&hex[2..4])?, digit(&hex[4..6])?)),
                8 => Some(Color { r: digit(&hex[0..2])?, g: digit(&hex[2..4])?, b: digit(&hex[4..6])?, a: digit(&hex[6..8])? }),
                _ => None,
            };
        }
        Some(match text {
            "black" => Color::rgb(0, 0, 0),
            "white" => Color::rgb(255, 255, 255),
            "red" => Color::rgb(255, 0, 0),
            "green" => Color::rgb(0, 128, 0),
            "blue" => Color::rgb(0, 0, 255),
            "yellow" => Color::rgb(255, 255, 0),
            "orange" => Color::rgb(255, 165, 0),
            "purple" => Color::rgb(128, 0, 128),
            "gray" => Color::rgb(128, 128, 128),
            _ => return None,
        })
    }
}

/// The names `Color::parse` reads, which a talk can't give a colour of its own.
const PARSED_NAMES: [&str; 9] = ["black", "white", "red", "green", "blue", "yellow", "orange", "purple", "gray"];

/// Whether a talk can name a colour `name`: a lower-case letter, then up to 31 lower-case
/// letters, digits and hyphens, and not one of the colour names that are always read.
pub fn is_colour_name(name: &str) -> bool {
    let mut chars = name.chars();
    let starts_with_a_letter = chars.next().is_some_and(|first| first.is_ascii_lowercase());
    starts_with_a_letter
        && name.len() <= 32
        && chars.all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || c == '-')
        && !PARSED_NAMES.contains(&name)
}

/// How far `panel` is from the background, towards white on a dark one and black on a light one.
const PANEL_STEP: f32 = 0.04;
/// How much of the text colour `muted` has, over the background.
const MUTED_TEXT: f32 = 0.65;

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Theme {
    pub background: Color,
    pub text: Color,
    pub accent: Color,
    pub font: String,
    pub mono_font: String,
    /// The colours the talk names, first one set first.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub colours: Vec<(String, Color)>,
}

impl Theme {
    /// The colour named `name`: the talk's own, or else the one each of `muted`, `panel`, `ok`,
    /// `warn`, `no`, `background`, `text` and `accent` falls back to, or else the accent.
    pub fn colour(&self, name: &str) -> Color {
        if let Some((_, colour)) = self.colours.iter().find(|(named, _)| named == name) {
            return *colour;
        }
        match name {
            "muted" => self.text.mix(self.background, MUTED_TEXT),
            "panel" if self.background.luminance() < 0.5 => self.background.lightened(PANEL_STEP),
            "panel" => self.background.darkened(PANEL_STEP),
            "ok" => Color::rgb(0x16, 0xa3, 0x4a),
            "warn" => Color::rgb(0xea, 0x58, 0x0c),
            "no" => Color::rgb(0xdc, 0x26, 0x26),
            "background" => self.background,
            "text" => self.text,
            _ => self.accent,
        }
    }
}

impl Default for Theme {
    fn default() -> Theme {
        Theme {
            background: Color::rgb(0xff, 0xff, 0xff),
            text: Color::rgb(0x1e, 0x29, 0x3b),
            accent: Color::rgb(0x25, 0x63, 0xeb),
            font: "Inter".into(),
            mono_font: "JetBrains Mono".into(),
            colours: Vec::new(),
        }
    }
}
