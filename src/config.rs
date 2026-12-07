use crate::lua;
use crate::schema::{
    Art, Schema,
    color::FetchColor,
    generate::{unknown_specs, uses_values},
    kind::StatKind,
    module::{
        ColorSymbol, ColorsModule, Format, Module, SeparatorModule, StatModule, TextModule,
        WidthMode,
    },
};
use colored::Colorize;
use mlua::{Lua, Table, Value};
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
/// dollar. Art without a marker is left as written, dollars included, and drawn
/// in the first color alone.
pub fn colorize_ascii(raw_lines: Vec<String>, palette: &[FetchColor]) -> Vec<String> {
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

    raw_lines.iter().map(|line| first.apply(line)).collect()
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
            out.push_str(&color.apply(run));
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

    parse_config(&chunk, &format!("{config_name}.lua"), &config_dir)
        .map_err(|e| ConfigError::Invalid(e.to_string()))
}

/// `name` is what Lua calls the chunk in its error messages, and `dir` is where
/// it can `require` other files from.
fn parse_config(chunk: &str, name: &str, dir: &Path) -> Result<Schema, mlua::Error> {
    let lua = lua::new(dir)?;
    // The `@` tells Lua this is a file name rather than source text.
    let table: Table = lua.load(chunk).set_name(format!("@{name}")).eval()?;
    parse_schema_from_lua(lua, table)
}

/// The values of a custom module: none if it doesn't set any, and `None` if its
/// function returned nil to say there is nothing to show.
fn custom_values(m: &Table) -> Result<Option<Vec<String>>, String> {
    let values = match m.get::<Value>("value").map_err(|e| lua::message(&e))? {
        Value::Nil => return Ok(Some(Vec::new())),
        Value::Function(f) => f
            .call::<mlua::MultiValue>(())
            .map_err(|e| lua::message(&e))?,
        value => mlua::MultiValue::from_iter([value]),
    };
    if values.front().is_none_or(Value::is_nil) {
        return Ok(None);
    }
    values
        .iter()
        .map(|v| match v {
            // Only the first decides whether there is a row.
            Value::Nil => Ok(String::new()),
            v => lua::to_text(v),
        })
        .collect::<Result<_, _>>()
        .map(Some)
}

/// A color nofetch doesn't know is dropped with a warning: a typo should be
/// visible, but it isn't worth refusing to draw over.
fn parse_color(name: &str, place: &str, warnings: &mut Vec<String>) -> Option<FetchColor> {
    let color = FetchColor::parse(name);
    if color.is_none() && !name.is_empty() {
        warnings.push(format!("unknown color '{name}' in {place}"));
    }
    color
}

fn parse_schema_from_lua(lua: Lua, table: Table) -> Result<Schema, mlua::Error> {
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

        let values = if kind_str == "custom" {
            match custom_values(&m) {
                Ok(Some(values)) => values,
                Ok(None) => continue,
                Err(reason) => {
                    warnings.push(format!("value of {place}: {reason}"));
                    continue;
                }
            }
        } else {
            Vec::new()
        };

        let text = |key: &str| m.get::<String>(key).ok().filter(|s| !s.is_empty());

        // With none of these a custom module is bare text, not a row.
        let is_row = ["label", "icon", "format"]
            .iter()
            .any(|key| m.contains_key(*key).unwrap_or(false));

        let module = match kind_str.as_str() {
            "colors" => Module::Colors(ColorsModule {
                symbol: m
                    .get::<String>("symbol")
                    .ok()
                    .map(|s| s.parse::<ColorSymbol>().unwrap())
                    .unwrap_or(ColorSymbol::Square),
            }),

            "custom" if m.get::<String>("fill").is_ok() => Module::Separator(SeparatorModule {
                fill: m.get("fill")?,
                value: values.into_iter().next(),
                width: m
                    .get::<String>("width")
                    .ok()
                    .map(|s| match s.as_str() {
                        "fit" => WidthMode::Fit,
                        "label" => WidthMode::Label,
                        _ => WidthMode::Full,
                    })
                    .unwrap_or(WidthMode::Full),
                color,
            }),

            "custom" if !is_row => Module::Text(TextModule {
                value: values.into_iter().next().unwrap_or_default(),
                color,
            }),

            _ => {
                let kind = parse_stat_kind(&kind_str).ok_or_else(|| {
                    mlua::Error::RuntimeError(format!("Unknown module type: '{}'", kind_str))
                })?;

                let format = match m.get::<Value>("format")? {
                    Value::Nil => None,
                    Value::Function(f) => Some(Format::Function(f)),
                    value => match lua::to_text(&value) {
                        Ok(text) => Some(text).filter(|s| !s.is_empty()).map(Format::Text),
                        Err(reason) => {
                            warnings.push(format!("format of {place}: {reason}"));
                            None
                        }
                    },
                };
                if let Some(Format::Text(format)) = &format {
                    for name in unknown_specs(format) {
                        warnings.push(format!("unknown '{name}' in the format of {place}"));
                    }
                }

                if kind == StatKind::Custom {
                    // `value = sh("...")` is nil when the command had nothing to
                    // say, and Lua can't tell that from no value at all. Hide
                    // the row if it would have shown one.
                    let wants_value = match &format {
                        None => true,
                        Some(Format::Text(format)) => uses_values(format),
                        Some(Format::Function(_)) => false,
                    };
                    if values.is_empty() && wants_value {
                        continue;
                    }
                } else if m.contains_key("value")? {
                    warnings.push(format!(
                        "{place} ignores 'value'; use a format function to change what it shows"
                    ));
                }

                Module::Stat(StatModule {
                    kind,
                    place,
                    values,
                    path: text("path"),
                    label: text("label"),
                    icon: text("icon"),
                    color,
                    format,
                    separator: text("separator"),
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
        lua,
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
        "terminal" => Some(StatKind::Terminal),
        "swap" => Some(StatKind::Swap),
        "battery" => Some(StatKind::Battery),
        "local_ip" => Some(StatKind::LocalIp),
        "custom" => Some(StatKind::Custom),
        _ => None,
    }
}

/// The `_small` version of a logo, which fastfetch has for the common ones.
pub fn small_variant(path: &Path) -> Option<PathBuf> {
    let stem = path.file_stem()?.to_str()?;
    get_art_path(&format!("{stem}_small")).filter(|p| !is_image(p))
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

    const BLUE: FetchColor = FetchColor::Color(colored::Color::Blue);
    const CYAN: FetchColor = FetchColor::Color(colored::Color::Cyan);

    #[test]
    fn the_built_in_config_parses() {
        let schema = parse_config(DEFAULT_CONFIG, "nofetch.lua", Path::new("")).unwrap();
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
            Path::new(""),
        )
        .unwrap();

        assert_eq!(schema.modules.len(), 3);
        assert_eq!(schema.art.unwrap().colors, Some(vec![BLUE]));
        assert_eq!(
            schema.warnings,
            [
                "unknown color 'cyna' in art.colors",
                "unknown 'gren' in the format of module 2 (cpu)",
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
        let palette = [BLUE, CYAN];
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
    fn unmarked_art_is_one_color_and_keeps_its_dollars() {
        let palette = [BLUE, CYAN];
        assert_eq!(
            colorized(&["$$a$$", "$$1"], &palette),
            ["<blue>$$a$$</>", "<blue>$$1</>"]
        );
    }

    #[test]
    fn errors_name_the_config() {
        let error =
            parse_config("return {\n  modules = {,}\n}", "mine.lua", Path::new("")).unwrap_err();
        assert!(error.to_string().contains("mine.lua:2"), "{error}");
    }

    /// The info column `modules` draws, without colors or outer spaces.
    fn drawn(modules: &str) -> (Vec<String>, Vec<String>) {
        let chunk = format!("return {{ modules = {{ {modules} }} }}");
        let schema = parse_config(&chunk, "test.lua", Path::new("")).unwrap();
        let data = crate::sys::SysData {
            gpu: "AMD Radeon".into(),
            displays: vec!["one".into(), "two".into()],
            ..Default::default()
        };
        let (lines, mut warnings) = schema.generate(&data);
        warnings.splice(0..0, schema.warnings);
        let lines = lines
            .iter()
            .flat_map(|l| clean_ascii(l))
            .map(|l| l.trim().to_string())
            .collect();
        (lines, warnings)
    }

    #[test]
    fn custom_rows_are_like_any_other() {
        let (lines, warnings) = drawn(
            r#"{ type = "custom", fill = "-", width = "label", value = "+{}+" },
               { type = "gpu", format = "|{label:pad}|{1}" },
               { type = "custom", label = "Song", format = "|{label:pad}|{1} by {2}",
                 value = function() return "Title", "Artist" end },
               { type = "custom", label = "Count", value = 42 },
               { type = "custom", label = "Section", format = "== {label} ==" },
               { type = "custom", value = "two\nlines" }"#,
        );
        assert_eq!(warnings, [""; 0]);
        assert_eq!(
            lines,
            [
                "+----+",
                "|GPU |AMD Radeon",
                "|Song|Title by Artist",
                "Count:  42",
                "== Section ==",
                "two",
                "lines",
            ]
        );
    }

    #[test]
    fn format_functions_get_the_values_and_return_a_format() {
        let (lines, warnings) = drawn(
            r#"{ type = "gpu", format = function(v)
                   return "{label:pad}|" .. v.label .. "|" .. v[1]:gsub("AMD ", "")
                 end },
               { type = "display", format = function(v) if v[1] ~= "one" then return v[1] end end }"#,
        );
        assert_eq!(warnings, [""; 0]);
        assert_eq!(lines, ["GPU|GPU|Radeon", "Display:  two"]);
    }

    #[test]
    fn hardware_that_is_not_there_is_hidden() {
        let (lines, warnings) = drawn(
            r#"{ type = "swap" }, { type = "battery" }, { type = "local_ip" },
               { type = "disk", path = "/nonexistent" }, { type = "gpu" }"#,
        );
        assert_eq!(warnings, [""; 0]);
        assert_eq!(lines, ["GPU:  AMD Radeon"]);
    }

    #[test]
    fn rows_with_nothing_to_show_are_hidden() {
        let (lines, warnings) = drawn(
            r#"{ type = "custom", label = "A", value = function() return nil, "why" end },
               { type = "custom", label = "B", value = nil },
               { type = "custom", value = function() end },
               { type = "gpu", format = function() end }"#,
        );
        assert_eq!((lines.len(), warnings.len()), (0, 0));
    }

    #[test]
    fn broken_functions_cost_only_their_own_row() {
        let (lines, warnings) = drawn(
            r#"{ type = "custom", label = "A", value = function() error("boom") end },
               { type = "gpu", format = function(v) return v.nope.x end },
               { type = "gpu", format = function() return {} end },
               { type = "gpu", value = "x", format = "{1}" }"#,
        );
        assert_eq!(lines, ["GPU:  AMD Radeon"]);
        assert_eq!(warnings.len(), 4, "{warnings:?}");
        let all = warnings.join("\n");
        for part in [
            "value of module 1 (custom): runtime error: test.lua:1: boom",
            "format of module 2 (gpu): runtime error: test.lua:2:",
            "format of module 3 (gpu): expected text, got a table",
            "module 4 (gpu) ignores 'value'",
        ] {
            assert!(all.contains(part), "{part}\n---\n{all}");
        }
    }
}
