use crate::schema::module::Module;

pub mod color;
pub mod generate;
pub mod kind;
pub mod module;

use color::FetchColor;
use colored::Color;

#[derive(Debug)]
pub struct Art {
    pub name: Option<String>,
    pub colors: Option<Vec<FetchColor>>,
}

impl Schema {
    /// The colors to draw `logo` in: the config's if it names any, else the
    /// logo's own, else ones that suit the OS.
    pub fn palette(&self, logo: &str, os_name: &str) -> Vec<FetchColor> {
        if let Some(colors) = self.art.as_ref().and_then(|art| art.colors.as_ref()) {
            return colors.clone();
        }
        if let Some(colors) = color::logo_palette(logo) {
            return colors;
        }

        let os = os_name.to_lowercase();

        let colors: &[Color] = if os.contains("cachy") {
            &[Color::Cyan, Color::Green]
        } else if os.contains("arch") || os.contains("artix") {
            &[Color::Cyan, Color::Blue]
        } else if os.contains("ubuntu") {
            &[Color::Red, Color::Yellow, Color::White]
        } else if os.contains("debian") {
            &[Color::Red, Color::White]
        } else if os.contains("fedora") {
            &[Color::Blue, Color::White]
        } else if os.contains("nixos") {
            &[Color::Blue, Color::Cyan]
        } else if os.contains("mint") {
            &[Color::Green, Color::White]
        } else if os.contains("void") {
            &[Color::Green, Color::Black]
        } else if os.contains("gentoo") {
            &[Color::Magenta, Color::White]
        } else if os.contains("windows") {
            &[Color::Blue, Color::Cyan, Color::White]
        } else if os.contains("mac") || os.contains("darwin") {
            &[
                Color::Green,
                Color::Yellow,
                Color::Red,
                Color::Magenta,
                Color::Blue,
                Color::Cyan,
            ]
        } else {
            &[Color::White]
        };
        colors.iter().copied().map(FetchColor::Color).collect()
    }
}

#[derive(Debug)]
pub struct Schema {
    pub art: Option<Art>,
    pub modules: Vec<Module>,
    /// Mistakes in the config that were worked around.
    pub warnings: Vec<String>,
    /// The state that functions in `modules` belong to, and die with.
    pub lua: mlua::Lua,
}
