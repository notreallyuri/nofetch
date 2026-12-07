use colored::{Color, Colorize};

#[derive(Debug, PartialEq, Clone)]
pub enum FetchColor {
    Color(Color),
    /// A raw SGR code such as `38;5;202`, as logo palettes are stored.
    Code(&'static str),
}

const NAMES: [(&str, Color); 17] = [
    ("black", Color::Black),
    ("red", Color::Red),
    ("green", Color::Green),
    ("yellow", Color::Yellow),
    ("blue", Color::Blue),
    ("magenta", Color::Magenta),
    ("cyan", Color::Cyan),
    ("white", Color::White),
    ("gray", Color::BrightBlack),
    ("bright_black", Color::BrightBlack),
    ("bright_red", Color::BrightRed),
    ("bright_green", Color::BrightGreen),
    ("bright_yellow", Color::BrightYellow),
    ("bright_blue", Color::BrightBlue),
    ("bright_magenta", Color::BrightMagenta),
    ("bright_cyan", Color::BrightCyan),
    ("bright_white", Color::BrightWhite),
];

impl FetchColor {
    /// A color by name, or by hex as `#7aa2f7` or `#abc`.
    pub fn parse(s: &str) -> Option<Self> {
        if let Some(hex) = s.strip_prefix('#') {
            return parse_hex(hex);
        }
        NAMES
            .iter()
            .find(|(name, _)| name.eq_ignore_ascii_case(s))
            .map(|(_, color)| Self::Color(*color))
    }

    /// `parse` for the command line, where a shell may take an unquoted `#` for
    /// the start of a comment: six hex digits do without it.
    pub fn parse_arg(s: &str) -> Result<Self, String> {
        Self::parse(s)
            .or_else(|| parse_hex(s).filter(|_| s.len() == 6))
            .ok_or_else(|| {
                let names: Vec<&str> = NAMES.iter().map(|(name, _)| *name).collect();
                format!("expected a hex color or one of: {}", names.join(", "))
            })
    }

    pub fn apply(&self, text: &str) -> String {
        match self {
            // Hex falls back to the nearest of the 16 on terminals that don't
            // advertise truecolor.
            Self::Color(color) => text.color(*color).to_string(),
            // `colored` can't take a raw code, but it still decides whether
            // to color at all (pipes, NO_COLOR).
            Self::Code(code) if colored::control::SHOULD_COLORIZE.should_colorize() => {
                format!("\x1b[{code}m{text}\x1b[0m")
            }
            Self::Code(_) => text.to_string(),
        }
    }
}

fn parse_hex(hex: &str) -> Option<FetchColor> {
    let digits: Vec<u8> = hex
        .chars()
        .map(|c| c.to_digit(16).map(|d| d as u8))
        .collect::<Option<_>>()?;
    let (r, g, b) = match digits[..] {
        [r, g, b] => (r * 17, g * 17, b * 17),
        [r1, r0, g1, g0, b1, b0] => (r1 * 16 + r0, g1 * 16 + g0, b1 * 16 + b0),
        _ => return None,
    };
    Some(FetchColor::Color(Color::TrueColor { r, g, b }))
}

const LOGO_COLORS: &str = include_str!("../../logo_colors.txt");

/// The palette fastfetch gives the logo of this name, if it is one of its own.
///
/// Always nine colors. Some logos use markers their palette doesn't define, and
/// are drawn to have those parts in the terminal's own color.
pub fn logo_palette(name: &str) -> Option<Vec<FetchColor>> {
    LOGO_COLORS
        .lines()
        .filter(|line| !line.starts_with('#'))
        .find_map(|line| {
            let (logo, codes) = line.split_once(' ')?;
            logo.eq_ignore_ascii_case(name)
                .then(|| codes.split(' ').chain(std::iter::repeat("39")))
                .map(|codes| codes.take(9).map(FetchColor::Code).collect())
        })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn colors_parse_by_name_and_hex() {
        let rgb = |r, g, b| Some(FetchColor::Color(Color::TrueColor { r, g, b }));
        assert_eq!(FetchColor::parse("#7aa2F7"), rgb(0x7a, 0xa2, 0xf7));
        assert_eq!(FetchColor::parse("#f0a"), rgb(0xff, 0x00, 0xaa));
        assert_eq!(
            FetchColor::parse("Bright_Red"),
            Some(FetchColor::Color(Color::BrightRed))
        );
        for bad in ["", "#", "#12", "#12345", "#ggg", "#ééé", "7aa2f7", "re"] {
            assert_eq!(FetchColor::parse(bad), None, "{bad}");
        }

        assert_eq!(FetchColor::parse_arg("7aa2f7").ok(), rgb(0x7a, 0xa2, 0xf7));
        assert!(FetchColor::parse_arg("bad").is_err());
    }

    #[test]
    fn logos_have_their_own_palettes() {
        use FetchColor::Code;
        let fedora = logo_palette("fedora").unwrap();
        assert_eq!(fedora[..3], [Code("34"), Code("37"), Code("39")]);
        assert_eq!(fedora.len(), 9);
        assert_eq!(logo_palette("Fedora"), logo_palette("fedora"));
        assert_eq!(logo_palette("fedor"), None);
        assert_eq!(logo_palette("#"), None);
    }

    #[test]
    fn every_palette_entry_is_an_sgr_code() {
        for line in LOGO_COLORS.lines().filter(|l| !l.starts_with('#')) {
            let (name, codes) = line.split_once(' ').expect(line);
            assert!(!name.is_empty());
            for code in codes.split(' ') {
                assert!(code.split(';').all(|n| n.parse::<u8>().is_ok()), "{line}");
            }
        }
    }
}
