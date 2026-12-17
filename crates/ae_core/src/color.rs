//! RGBA colors with alpha compositing.

/// 8-bit RGBA color. Alpha is used when layers and draw calls composite.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub struct Rgba {
    /// Red.
    pub r: u8,
    /// Green.
    pub g: u8,
    /// Blue.
    pub b: u8,
    /// Alpha: 0 transparent, 255 opaque.
    pub a: u8,
}

/// Shorthand for an opaque [`Rgba`].
pub const fn rgb(r: u8, g: u8, b: u8) -> Rgba {
    Rgba::rgb(r, g, b)
}

impl Rgba {
    /// Nothing: what is under it shows.
    pub const TRANSPARENT: Rgba = Rgba::new(0, 0, 0, 0);
    /// Black.
    pub const BLACK: Rgba = Rgba::rgb(0, 0, 0);
    /// White.
    pub const WHITE: Rgba = Rgba::rgb(255, 255, 255);
    /// Gray.
    pub const GRAY: Rgba = Rgba::rgb(128, 128, 128);
    /// Dark gray.
    pub const DARK_GRAY: Rgba = Rgba::rgb(64, 64, 64);
    /// Light gray.
    pub const LIGHT_GRAY: Rgba = Rgba::rgb(192, 192, 192);
    /// Red.
    pub const RED: Rgba = Rgba::rgb(220, 50, 47);
    /// Green.
    pub const GREEN: Rgba = Rgba::rgb(80, 200, 80);
    /// Blue.
    pub const BLUE: Rgba = Rgba::rgb(60, 120, 230);
    /// Yellow.
    pub const YELLOW: Rgba = Rgba::rgb(240, 210, 60);
    /// Orange.
    pub const ORANGE: Rgba = Rgba::rgb(240, 140, 40);
    /// Cyan.
    pub const CYAN: Rgba = Rgba::rgb(60, 200, 210);
    /// Magenta.
    pub const MAGENTA: Rgba = Rgba::rgb(200, 70, 200);

    /// An opaque colour.
    pub const fn rgb(r: u8, g: u8, b: u8) -> Self {
        Self { r, g, b, a: 255 }
    }
    /// A colour with alpha.
    pub const fn new(r: u8, g: u8, b: u8, a: u8) -> Self {
        Self { r, g, b, a }
    }
    /// The same colour with alpha `a`.
    pub const fn with_alpha(self, a: u8) -> Self {
        Self { a, ..self }
    }

    /// Parse `#rgb`, `#rgba`, `#rrggbb` or `#rrggbbaa` (the `#` is optional).
    pub fn hex(s: &str) -> Option<Self> {
        let s = s.strip_prefix('#').unwrap_or(s);
        // Hex digits only (`from_str_radix` would also take a leading `+`).
        if !s.bytes().all(|b| b.is_ascii_hexdigit()) {
            return None;
        }
        let nib = |i: usize| u8::from_str_radix(&s[i..i + 1], 16).ok().map(|v| v * 17);
        let byte = |i: usize| u8::from_str_radix(&s[i..i + 2], 16).ok();
        match s.len() {
            3 => Some(Self::rgb(nib(0)?, nib(1)?, nib(2)?)),
            4 => Some(Self::new(nib(0)?, nib(1)?, nib(2)?, nib(3)?)),
            6 => Some(Self::rgb(byte(0)?, byte(2)?, byte(4)?)),
            8 => Some(Self::new(byte(0)?, byte(2)?, byte(4)?, byte(6)?)),
            _ => None,
        }
    }

    /// From hue (degrees), saturation and value (0..=1).
    pub fn from_hsv(h: f32, s: f32, v: f32) -> Self {
        let h = h.rem_euclid(360.0) / 60.0;
        let c = v * s;
        let x = c * (1.0 - (h % 2.0 - 1.0).abs());
        let (r, g, b) = match h as u32 {
            0 => (c, x, 0.0),
            1 => (x, c, 0.0),
            2 => (0.0, c, x),
            3 => (0.0, x, c),
            4 => (x, 0.0, c),
            _ => (c, 0.0, x),
        };
        let m = v - c;
        let f = |u: f32| ((u + m).clamp(0.0, 1.0) * 255.0).round() as u8;
        Self::rgb(f(r), f(g), f(b))
    }

    /// Linear interpolation (`t` = 0 gives `self`, 1 gives `o`).
    pub fn lerp(self, o: Rgba, t: f32) -> Rgba {
        let t = t.clamp(0.0, 1.0);
        let f = |a: u8, b: u8| (a as f32 + (b as f32 - a as f32) * t).round() as u8;
        Rgba::new(f(self.r, o.r), f(self.g, o.g), f(self.b, o.b), f(self.a, o.a))
    }

    /// Multiply RGB by `k` (brightness), keeping alpha.
    pub fn scale(self, k: f32) -> Rgba {
        let f = |c: u8| (c as f32 * k).round().clamp(0.0, 255.0) as u8;
        Rgba::new(f(self.r), f(self.g), f(self.b), self.a)
    }

    /// Component-wise multiply: tint `self` by `o` (e.g. colored light).
    pub fn tint(self, o: Rgba) -> Rgba {
        let f = |a: u8, b: u8| ((a as u16 * b as u16 + 127) / 255) as u8;
        Rgba::new(f(self.r, o.r), f(self.g, o.g), f(self.b, o.b), f(self.a, o.a))
    }

    /// Perceived brightness in 0..=1 (Rec. 709 weights).
    pub fn luminance(self) -> f32 {
        (0.2126 * self.r as f32 + 0.7152 * self.g as f32 + 0.0722 * self.b as f32) / 255.0
    }

    /// Porter-Duff "source over": composite `self` on top of `dst`.
    pub fn over(self, dst: Rgba) -> Rgba {
        match self.a {
            255 => return self,
            0 => return dst,
            _ => {}
        }
        let sa = self.a as f32 / 255.0;
        let da = dst.a as f32 / 255.0;
        let oa = sa + da * (1.0 - sa);
        let ch = |s: u8, d: u8| ((s as f32 * sa + d as f32 * da * (1.0 - sa)) / oa).round() as u8;
        Rgba::new(ch(self.r, dst.r), ch(self.g, dst.g), ch(self.b, dst.b), (oa * 255.0).round() as u8)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parse_hex() {
        assert_eq!(Rgba::hex("#f80"), Some(rgb(255, 136, 0)));
        assert_eq!(Rgba::hex("102030"), Some(rgb(16, 32, 48)));
        assert_eq!(Rgba::hex("#10203040"), Some(Rgba::new(16, 32, 48, 64)));
        assert_eq!(Rgba::hex("#12"), None);
        assert_eq!(Rgba::hex("#zzz"), None);
        assert_eq!(Rgba::hex("+f+f+f"), None);
        assert_eq!(Rgba::hex("#+fff"), None);
    }

    #[test]
    fn over_compositing() {
        assert_eq!(Rgba::RED.over(Rgba::BLUE), Rgba::RED);
        assert_eq!(Rgba::TRANSPARENT.over(Rgba::BLUE), Rgba::BLUE);
        let half = Rgba::WHITE.with_alpha(128).over(Rgba::BLACK);
        assert_eq!(half.a, 255);
        assert!((127..=129).contains(&half.r));
    }

    #[test]
    fn hsv_primaries() {
        assert_eq!(Rgba::from_hsv(0.0, 1.0, 1.0), rgb(255, 0, 0));
        assert_eq!(Rgba::from_hsv(120.0, 1.0, 1.0), rgb(0, 255, 0));
        assert_eq!(Rgba::from_hsv(240.0, 1.0, 1.0), rgb(0, 0, 255));
    }
}
