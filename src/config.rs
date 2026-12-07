use crate::schema::{
    Art, Schema,
    color::FetchColor,
    generate::unknown_colors,
    kind::StatKind,
    module::{
        ColorSymbol, ColorsModule, Module, SeparatorModule, StatModule, TextModule, WidthMode,
    },
};
use colored::Colorize;
use mlua::{Lua, Table};
use regex::Regex;
use std::{
    fs,
    path::{Path, PathBuf},
    sync::OnceLock,
};

/// The config `--config` falls back to, and the only one written on first run.
pub const DEFAULT_NAME: &str = "nofetch";
const DEFAULT_CONFIG: &str = include_str!("../default_nofetch.lua");
const DEFAULT_ART: &str = include_str!("../default_art.txt");

pub fn get_config_path() -> PathBuf {
    #[cfg(target_os = "windows")]
    {
        directories::UserDirs::new()
            .map(|u| {
                u.home_dir()
                    .join("AppData")
                    .join("Roaming")
                    .join("nothings")
            })
            .expect("Could not find Roaming AppData")
    }
    #[cfg(not(target_os = "windows"))]
    {
        directories::ProjectDirs::from("", "", "nothings")
            .map(|d| d.config_dir().to_path_buf())
            .expect("Could not find config directory")
    }
}

/// Names of the files in `dir` with the given extension. With none given,
/// every file counts and only `.txt` is trimmed: art is named with its
/// extension when it is an image, and without when it is text.
fn list_names(dir: &Path, extension: Option<&str>) -> Vec<String> {
    let Ok(entries) = fs::read_dir(dir) else {
        return Vec::new();
    };
    entries
        .flatten()
        .map(|e| e.path())
        // Follows symlinks, which is all a Home Manager config consists of.
        .filter(|p| p.is_file())
        .filter_map(|p| {
            let name = p.file_name()?.to_str()?;
            match extension {
                Some(ext) => name.strip_suffix(ext).map(str::to_string),
                None => Some(name.strip_suffix(".txt").unwrap_or(name).to_string()),
            }
        })
        .collect()
}

pub fn available_configs() -> Vec<String> {
    let mut names = list_names(&get_config_path(), Some(".lua"));
    names.sort();
    names
}

pub fn available_arts() -> Vec<String> {
    let dir = get_config_path().join("arts");
    let mut names = list_names(&dir, None);
    names.extend(list_names(&dir.join("logos"), None));
    names.sort();
    names.dedup();
    names
}

static ANSI_REGEX: OnceLock<Regex> = OnceLock::new();

/// Color a logo, by its own markers if it has any.
///
/// fastfetch logos work unmodified: `$1` to `$9` switch to that color of the
/// palette until the next marker, across line breaks, and `$$` is a literal
/// dollar. Art without a marker is left as written, dollars included, and the
/// palette is spread over it in horizontal bands.
pub fn colorize_ascii(raw_lines: Vec<String>, palette: &[FetchColor]) -> Vec<String> {
    let total_lines = raw_lines.len();
    let Some(first) = palette.first() else {
        return raw_lines;
    };

    if raw_lines.iter().any(|line| has_marker(line)) {
        let mut color = first;
        return raw_lines
            .iter()
            .map(|line| colorize_marked(line, palette, &mut color))
            .collect();
    }

    raw_lines
        .iter()
        .enumerate()
        .map(|(i, line)| {
            palette[(i * palette.len()) / total_lines]
                .apply(line)
                .to_string()
        })
        .collect()
}

/// `$$1` is an escaped dollar before a one, so pairs are skipped whole.
fn has_marker(line: &str) -> bool {
    let mut chars = line.chars();
    while let Some(c) = chars.next() {
        if c == '$' && matches!(chars.next(), Some('1'..='9')) {
            return true;
        }
    }
    false
}

/// Logos number their markers for a palette of their own, often longer than
/// ours, so the palette repeats: two colors alternate over `$1` to `$6`, and a
/// single one paints the whole logo.
fn colorize_marked<'a>(
    line: &str,
    palette: &'a [FetchColor],
    color: &mut &'a FetchColor,
) -> String {
    let mut out = String::new();
    let mut run = String::new();
    let mut chars = line.chars().peekable();

    let mut flush = |run: &mut String, color: &FetchColor| {
        if !run.is_empty() {
            out.push_str(&color.apply(run).to_string());
            run.clear();
        }
    };

    while let Some(c) = chars.next() {
        if c != '$' {
            run.push(c);
            continue;
        }
        match chars.peek() {
            Some(&digit @ '1'..='9') => {
                chars.next();
                flush(&mut run, color);
                *color = &palette[(digit as usize - '1' as usize) % palette.len()];
            }
            Some('$') => {
                chars.next();
                run.push('$');
            }
            _ => run.push('$'),
        }
    }

    flush(&mut run, color);
    out
}

fn clean_ascii(content: &str) -> Vec<String> {
    let re = ANSI_REGEX.get_or_init(|| Regex::new(r"\x1B\[[0-9;?]*[a-zA-Z]").unwrap());
    let cleaned = re.replace_all(content.trim_end(), "");
    cleaned.lines().map(|s| s.to_string()).collect()
}

pub fn load_ascii(path: &Path) -> std::io::Result<Vec<String>> {
    Ok(clean_ascii(&String::from_utf8_lossy(&fs::read(path)?)))
}

/// Built-in OS-neutral logo, used when art was auto-detected but no matching
/// file exists yet (e.g. a fresh install with an unpopulated `arts/` folder).
pub fn default_ascii() -> Vec<String> {
    clean_ascii(DEFAULT_ART)
}

pub fn is_image(path: &Path) -> bool {
    matches!(
        path.extension().and_then(|s| s.to_str()),
        Some("png") | Some("jpg") | Some("jpeg") | Some("webp") | Some("gif")
    )
}

pub enum ConfigError {
    /// No config by that name. Only the default one is ever created.
    NotFound,
    /// It exists, or should, but could not be read, written or evaluated.
    Invalid(String),
}

pub fn load_config(config_name: &str) -> Result<Schema, ConfigError> {
    let config_dir = get_config_path();
    let path = config_dir.join(format!("{config_name}.lua"));

    if !path.exists() {
        if config_name != DEFAULT_NAME {
            return Err(ConfigError::NotFound);
        }

        fs::create_dir_all(&config_dir)
            .and_then(|()| fs::write(&path, DEFAULT_CONFIG))
            .map_err(|e| {
                ConfigError::Invalid(format!("could not create {}: {e}", path.display()))
            })?;

        println!(
            "  {} Created default config at {}",
            "󰌵".blue(),
            path.display()
        );
    }

    let chunk = fs::read_to_string(&path)
        .map_err(|e| ConfigError::Invalid(format!("could not read {}: {e}", path.display())))?;

    parse_config(&chunk, &format!("{config_name}.lua"))
        .map_err(|e| ConfigError::Invalid(e.to_string()))
}

/// `name` is what Lua calls the chunk in its error messages.
fn parse_config(chunk: &str, name: &str) -> Result<Schema, mlua::Error> {
    let lua = Lua::new();
    // The `@` tells Lua this is a file name rather than source text.
    let table: Table = lua.load(chunk).set_name(format!("@{name}")).eval()?;
    parse_schema_from_lua(table)
}

/// A color nofetch doesn't know is dropped with a warning: a typo should be
/// visible, but it isn't worth refusing to draw over.
fn parse_color(name: &str, place: &str, warnings: &mut Vec<String>) -> Option<FetchColor> {
    let color = FetchColor::from_str_name(name);
    if color.is_none() && !name.is_empty() {
        warnings.push(format!("unknown color '{name}' in {place}"));
    }
    color
}

fn parse_schema_from_lua(table: Table) -> Result<Schema, mlua::Error> {
    let mut warnings = Vec::new();

    let art = if let Ok(art_table) = table.get::<Table>("art") {
        let name: Option<String> = art_table.get("name").ok();
        let colors: Vec<FetchColor> = art_table
            .get::<Table>("colors")
            .map(|t| {
                t.sequence_values::<String>()
                    .filter_map(|v| v.ok())
                    .filter_map(|s| parse_color(&s, "art.colors", &mut warnings))
                    .collect()
            })
            .unwrap_or_default();

        Some(Art {
            name,
            colors: if colors.is_empty() {
                None
            } else {
                Some(colors)
            },
        })
    } else {
        None
    };

    let modules_table: Table = table.get("modules")?;
    let mut modules = Vec::new();

    for (i, module_val) in modules_table.sequence_values::<Table>().enumerate() {
        let m = module_val?;
        let kind_str: String = m.get("type")?;

        // Types repeat, so number the module the way Lua would.
        let place = format!("module {} ({kind_str})", i + 1);
        let color = m
            .get::<String>("color")
            .ok()
            .and_then(|s| parse_color(&s, &place, &mut warnings));

        let module = match kind_str.as_str() {
            "colors" => Module::Colors(ColorsModule {
                symbol: m
                    .get::<String>("symbol")
                    .ok()
                    .map(|s| s.parse::<ColorSymbol>().unwrap())
                    .unwrap_or(ColorSymbol::Square),
            }),

            "custom" => {
                if let Ok(fill) = m.get::<String>("fill") {
                    Module::Separator(SeparatorModule {
                        fill,
                        value: m.get("value").ok(),
                        width: m
                            .get::<String>("width")
                            .ok()
                            .map(|s| match s.as_str() {
                                "fit" => WidthMode::Fit,
                                _ => WidthMode::Full,
                            })
                            .unwrap_or(WidthMode::Full),
                        color,
                    })
                } else {
                    Module::Text(TextModule {
                        value: m.get("value").unwrap_or_default(),
                        color,
                    })
                }
            }

            _ => {
                let format = m.get::<String>("format").ok().filter(|s| !s.is_empty());
                for name in format.iter().flat_map(|f| unknown_colors(f)) {
                    warnings.push(format!("unknown color '{name}' in the format of {place}"));
                }

                Module::Stat(StatModule {
                    kind: parse_stat_kind(&kind_str).ok_or_else(|| {
                        mlua::Error::RuntimeError(format!("Unknown module type: '{}'", kind_str))
                    })?,
                    path: m.get::<String>("path").ok().filter(|s| !s.is_empty()),
                    label: m.get::<String>("label").ok().filter(|s| !s.is_empty()),
                    icon: m.get::<String>("icon").ok().filter(|s| !s.is_empty()),
                    color,
                    format,
                    separator: m.get::<String>("separator").ok().filter(|s| !s.is_empty()),
                    thresholds: m.get::<Table>("thresholds").ok().and_then(|t| {
                        let v: Vec<f64> = t.sequence_values().filter_map(|v| v.ok()).collect();
                        if v.len() >= 2 {
                            Some([v[0], v[1]])
                        } else {
                            None
                        }
                    }),
                })
            }
        };

        modules.push(module);
    }

    Ok(Schema {
        art,
        modules,
        warnings,
    })
}

fn parse_stat_kind(s: &str) -> Option<StatKind> {
    match s {
        "os" => Some(StatKind::Os),
        "title" => Some(StatKind::Title),
        "os_age" => Some(StatKind::OsAge),
        "kernel" => Some(StatKind::Kernel),
        "uptime" => Some(StatKind::Uptime),
        "memory" => Some(StatKind::Memory),
        "cpu" => Some(StatKind::Cpu),
        "packages" => Some(StatKind::Packages),
        "wm" => Some(StatKind::Wm),
        "display" => Some(StatKind::Display),
        "gpu" => Some(StatKind::Gpu),
        "gpu_driver" => Some(StatKind::GpuDriver),
        "disk" => Some(StatKind::Disk),
        "shell" => Some(StatKind::Shell),
        _ => None,
    }
}

pub fn get_art_path(art_name: &str) -> Option<PathBuf> {
    let ascii_dir = get_config_path().join("arts");
    let clean_name = art_name.trim();
    let lower_name = clean_name.to_lowercase();

    // Bare first, so `kitty.gif` and extensionless ASCII files both work.
    const EXTENSIONS: [&str; 7] = ["", ".txt", ".png", ".jpg", ".jpeg", ".webp", ".gif"];

    [
        (ascii_dir.clone(), clean_name),
        (ascii_dir.join("logos"), lower_name.as_str()),
    ]
    .iter()
    .flat_map(|(dir, name)| EXTENSIONS.map(|ext| dir.join(format!("{name}{ext}"))))
    .find(|p| p.is_file())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_built_in_config_parses() {
        let schema = parse_config(DEFAULT_CONFIG, "nofetch.lua").unwrap();
        assert!(!schema.modules.is_empty());
    }

    #[test]
    fn unknown_colors_warn_but_still_load() {
        let schema = parse_config(
            r#"return {
                art = { colors = { "blue", "cyna" } },
                modules = {
                    { type = "os", color = "RED", format = "{label:blue} {1:dynamic} {x:y}" },
                    { type = "cpu", color = "", format = "{label:gren} {1}" },
                    { type = "custom", value = "hi", color = "purple" },
                },
            }"#,
            "test.lua",
        )
        .unwrap();

        assert_eq!(schema.modules.len(), 3);
        assert_eq!(schema.art.unwrap().colors, Some(vec![FetchColor::Blue]));
        assert_eq!(
            schema.warnings,
            [
                "unknown color 'cyna' in art.colors",
                "unknown color 'gren' in the format of module 2 (cpu)",
                "unknown color 'purple' in module 3 (custom)",
            ]
        );
    }

    /// Colorize, then spell escapes out so the test doesn't depend on whether
    /// `colored` thinks it is writing to a terminal.
    fn colorized(lines: &[&str], palette: &[FetchColor]) -> Vec<String> {
        colored::control::set_override(true);
        colorize_ascii(lines.iter().map(|l| l.to_string()).collect(), palette)
            .iter()
            .map(|l| {
                l.replace("\x1b[34m", "<blue>")
                    .replace("\x1b[36m", "<cyan>")
                    .replace("\x1b[0m", "</>")
            })
            .collect()
    }

    #[test]
    fn markers_color_within_and_across_lines() {
        let palette = [FetchColor::Blue, FetchColor::Cyan];
        assert_eq!(
            colorized(&["a$2b$1c$2", "d", "$3e $$5 $x $"], &palette),
            [
                "<blue>a</><cyan>b</><blue>c</>",
                "<cyan>d</>",
                // $3 wraps around to the first color.
                "<blue>e $5 $x $</>",
            ]
        );
    }

    #[test]
    fn unmarked_art_keeps_its_bands_and_dollars() {
        let palette = [FetchColor::Blue, FetchColor::Cyan];
        assert_eq!(
            colorized(&["$$a$$", "$$1"], &palette),
            ["<blue>$$a$$</>", "<cyan>$$1</>"]
        );
    }

    #[test]
    fn errors_name_the_config() {
        let error = parse_config("return {\n  modules = {,}\n}", "mine.lua").unwrap_err();
        assert!(error.to_string().contains("mine.lua:2"), "{error}");
    }
}
