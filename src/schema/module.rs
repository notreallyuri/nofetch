use std::str::FromStr;

use super::{color::FetchColor, kind::StatKind};

#[derive(Debug, PartialEq)]
pub enum WidthMode {
    Full,
    Fit,
    /// As wide as a `{label:pad}`, to close a box around the labels.
    Label,
}

#[derive(Debug)]
pub enum Format {
    Text(String),
    /// Called with the row's values, and returns the text to use.
    Function(mlua::Function),
}

#[derive(Debug)]
pub struct StatModule {
    pub kind: StatKind,
    /// What to call this module in a warning.
    pub place: String,
    /// The values of a custom module. Other kinds get theirs from the system.
    pub values: Vec<String>,
    pub path: Option<String>,
    pub label: Option<String>,
    pub icon: Option<String>,
    pub color: Option<FetchColor>,
    pub format: Option<Format>,
    pub separator: Option<String>,
    pub thresholds: Option<[f64; 2]>,
}

impl StatModule {
    /// When `{1:dynamic}` turns yellow, then red.
    pub fn thresholds(&self) -> [f64; 2] {
        self.thresholds.unwrap_or(match self.kind {
            StatKind::Battery => [50.0, 20.0],
            _ => [60.0, 80.0],
        })
    }

    pub fn display_label(&self) -> &str {
        self.label
            .as_deref()
            .unwrap_or_else(|| self.kind.default_label())
    }
}

#[derive(Debug)]
pub struct SeparatorModule {
    pub fill: String,
    pub value: Option<String>,
    pub width: WidthMode,
    pub color: Option<FetchColor>,
}

#[derive(Debug)]
pub struct TextModule {
    pub value: String,
    pub color: Option<FetchColor>,
}

#[derive(Debug)]
pub struct ColorsModule {
    pub symbol: ColorSymbol,
}

#[derive(Debug)]
pub enum ColorSymbol {
    Circle,
    Square,
    SmallSquare,
    Custom(String),
}

#[derive(Debug)]
pub enum Module {
    Stat(StatModule),
    Separator(SeparatorModule),
    Text(TextModule),
    Colors(ColorsModule),
}

impl FromStr for ColorSymbol {
    type Err = std::convert::Infallible;

    fn from_str(s: &str) -> Result<Self, Self::Err> {
        Ok(match s {
            "circle" => ColorSymbol::Circle,
            "small_square" => ColorSymbol::SmallSquare,
            "square" => ColorSymbol::Square,
            other => ColorSymbol::Custom(other.to_string()),
        })
    }
}

impl ColorSymbol {
    pub fn as_parts(&self) -> (&str, &str) {
        match self {
            ColorSymbol::Circle => ("●", " "),
            ColorSymbol::Square => ("███", ""),
            ColorSymbol::SmallSquare => ("▪", " "),
            ColorSymbol::Custom(s) => (s, " "),
        }
    }
}
