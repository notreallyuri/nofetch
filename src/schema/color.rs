use colored::Colorize;

#[derive(Debug, PartialEq, Clone)]
pub enum FetchColor {
    Black,
    Red,
    Green,
    Yellow,
    Blue,
    Magenta,
    Cyan,
    White,
    Gray,
    /// A raw SGR code such as `38;5;202`, for logo palettes that reach past the
    /// named colors. Configs can't spell these.
    Code(&'static str),
}

impl FetchColor {
    /// Every name `from_str_name` accepts. Kept beside it so `--help` can list
    /// the palette without a second copy of the table drifting out of date.
    pub const NAMES: [&'static str; 9] = [
        "black", "red", "green", "yellow", "blue", "magenta", "cyan", "white", "gray",
    ];

    pub fn from_str_name(s: &str) -> Option<Self> {
        match s.to_lowercase().as_str() {
            "black" => Some(FetchColor::Black),
            "red" => Some(FetchColor::Red),
            "green" => Some(FetchColor::Green),
            "yellow" => Some(FetchColor::Yellow),
            "blue" => Some(FetchColor::Blue),
            "magenta" => Some(FetchColor::Magenta),
            "cyan" => Some(FetchColor::Cyan),
            "white" => Some(FetchColor::White),
            "gray" => Some(FetchColor::Gray),
            _ => None,
        }
    }

    pub fn apply(&self, text: &str) -> String {
        let colored = match self {
            FetchColor::Black => text.black(),
            FetchColor::Red => text.red(),
            FetchColor::Green => text.green(),
            FetchColor::Yellow => text.yellow(),
            FetchColor::Blue => text.blue(),
            FetchColor::Magenta => text.magenta(),
            FetchColor::Cyan => text.cyan(),
            FetchColor::White => text.white(),
            FetchColor::Gray => text.bright_black(),
            // `colored` can't take a raw code, but it still decides whether
            // to color at all (pipes, NO_COLOR).
            FetchColor::Code(code) if colored::control::SHOULD_COLORIZE.should_colorize() => {
                return format!("\x1b[{code}m{text}\x1b[0m");
            }
            FetchColor::Code(_) => return text.to_string(),
        };
        colored.to_string()
    }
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
