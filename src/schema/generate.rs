use super::{
    Schema,
    color::FetchColor,
    kind::StatKind,
    module::{Format, Module, SeparatorModule, StatModule, WidthMode},
};
use crate::{lua, render::visible_width, sys::SysData};
use colored::Colorize;
use regex::Regex;
use std::sync::OnceLock;

static TOKEN_REGEX: OnceLock<Regex> = OnceLock::new();

fn token_regex() -> &'static Regex {
    TOKEN_REGEX.get_or_init(|| Regex::new(r"\{(\w+)((?::#?\w+)*)\}").unwrap())
}

/// What can follow a token's name, as in `{label:blue:pad}`, in any order.
enum Spec {
    Color(FetchColor),
    /// Colored by `thresholds`.
    Dynamic,
    /// Padded to this many columns.
    Width(u16),
    /// Padded to the widest label that asks for it.
    Pad,
}

impl Spec {
    /// The specs in `{token:a:b}`'s `:a:b`, with the text of any unknown one.
    fn parse_all<'a>(token: &str, specs: &'a str) -> Vec<Result<Spec, &'a str>> {
        specs
            .split(':')
            .skip(1)
            .map(|spec| match spec.to_lowercase().as_str() {
                "dynamic" | "auto" => Ok(Spec::Dynamic),
                // Only labels line up across modules.
                "pad" if token == "label" => Ok(Spec::Pad),
                name => FetchColor::parse(name)
                    .map(Spec::Color)
                    .or_else(|| name.parse().ok().map(Spec::Width))
                    .ok_or(spec),
            })
            .collect()
    }
}

/// Parts of a format that `format_output` would silently skip.
pub fn unknown_specs(format: &str) -> Vec<&str> {
    token_regex()
        .captures_iter(format)
        .map(|caps| caps.extract())
        // Any other token is printed as it stands, so its specs mean nothing.
        .filter(|(_, [token, _])| *token == "label" || token.parse::<usize>().is_ok())
        .flat_map(|(_, [token, specs])| Spec::parse_all(token, specs))
        .filter_map(Result::err)
        .collect()
}

fn pads_label(format: &str) -> bool {
    token_regex()
        .captures_iter(format)
        .flat_map(|caps| Spec::parse_all(&caps[1], caps.get(2).map_or("", |m| m.as_str())))
        .any(|spec| matches!(spec, Ok(Spec::Pad)))
}

pub fn format_output(
    format: &str,
    [warn, alarm]: [f64; 2],
    values: &[String],
    label: &str,
    label_width: usize,
) -> String {
    // `{ 60, 80 }` is for things that fill up, `{ 50, 20 }` for ones that run out.
    let reached = |n: f64, limit: f64| {
        if warn <= alarm {
            n >= limit
        } else {
            n <= limit
        }
    };

    token_regex()
        .replace_all(format, |caps: &regex::Captures| {
            let token = &caps[1];

            let val = if token == "label" {
                label
            } else if let Ok(index) = token.parse::<usize>()
                && index > 0
                && index <= values.len()
            {
                &values[index - 1]
            } else {
                return caps[0].to_string();
            };

            let mut text = val.to_string();
            let mut width = 0;

            for spec in Spec::parse_all(token, &caps[2]).into_iter().flatten() {
                match spec {
                    Spec::Color(color) => text = color.apply(val),
                    Spec::Dynamic => {
                        let num: String = val
                            .chars()
                            .filter(|c| c.is_ascii_digit() || *c == '.' || *c == '-')
                            .collect();
                        text = match num.parse::<f64>() {
                            Ok(n) if reached(n, alarm) => val.red().to_string(),
                            Ok(n) if reached(n, warn) => val.yellow().to_string(),
                            Ok(_) => val.green().to_string(),
                            Err(_) => val.to_string(),
                        };
                    }
                    Spec::Width(n) => width = usize::from(n),
                    Spec::Pad => width = label_width,
                }
            }

            // Outside the color, so an underline or background can't leak in.
            text + &" ".repeat(width.saturating_sub(visible_width(val)))
        })
        .to_string()
}

/// Whether a format shows any of the row's values.
pub fn uses_values(format: &str) -> bool {
    token_regex()
        .captures_iter(format)
        .any(|caps| caps[1].parse::<usize>().is_ok())
}

/// A module's values, once per line it takes up. That is no lines at all for
/// hardware this machine doesn't have.
fn rows(m: &StatModule, data: &SysData) -> Vec<Vec<String>> {
    let value = match &m.kind {
        StatKind::Title => return vec![vec![data.user.clone(), data.host.clone()]],
        StatKind::Os => return vec![vec![data.os.clone(), data.kernel.clone()]],
        StatKind::Display => return data.displays.iter().map(|d| vec![d.clone()]).collect(),
        StatKind::Memory => return vec![gib_stats(data.mem_used_b, data.mem_total_b)],
        StatKind::Disk => {
            let default_path = if cfg!(target_os = "windows") {
                "C:\\"
            } else {
                "/"
            };
            let target = m.path.as_deref().unwrap_or(default_path);
            return data
                .disks
                .get(target)
                .map(|(used, total)| gib_stats(*used, *total))
                .into_iter()
                .collect();
        }
        StatKind::Swap if data.swap_total_b == 0 => return Vec::new(),
        StatKind::Swap => return vec![gib_stats(data.swap_used_b, data.swap_total_b)],
        StatKind::Battery => {
            return data
                .batteries
                .iter()
                .map(|(charge, status)| vec![charge.clone(), status.clone()])
                .collect();
        }
        StatKind::Terminal => {
            let (name, version) = &data.terminal;
            return vec![vec![name.clone(), version.clone()]];
        }
        StatKind::LocalIp => return data.local_ip.iter().map(|ip| vec![ip.clone()]).collect(),
        StatKind::Custom => return vec![m.values.clone()],
        StatKind::Kernel => &data.kernel,
        StatKind::Shell => &data.shell,
        StatKind::Uptime => &data.uptime,
        StatKind::Cpu => &data.cpu,
        StatKind::Gpu => &data.gpu,
        StatKind::GpuDriver => &data.gpu_driver,
        StatKind::Packages => &data.packages,
        StatKind::Wm => &data.wm,
        StatKind::OsAge => &data.os_age,
    };
    vec![vec![value.clone()]]
}

impl Schema {
    /// The text of a row's format, if it has one. `Err` hides the row, with a
    /// reason unless the function asked for that by returning nil.
    fn resolve_format(
        &self,
        m: &StatModule,
        values: &[String],
    ) -> Result<Option<String>, Option<String>> {
        let function = match &m.format {
            None => return Ok(None),
            Some(Format::Text(text)) => return Ok(Some(text.clone())),
            Some(Format::Function(function)) => function,
        };

        let call = || {
            let argument = self.lua.create_sequence_from(values.iter().cloned())?;
            argument.set("label", m.display_label())?;
            function.call::<mlua::Value>(argument)
        };
        match call() {
            Ok(mlua::Value::Nil) => Err(None),
            Ok(value) => lua::to_text(&value).map(Some).map_err(Some),
            Err(e) => Err(Some(lua::message(&e))),
        }
    }

    /// The info column, and anything that went wrong in the config's functions.
    pub fn generate(&self, data: &SysData) -> (Vec<String>, Vec<String>) {
        enum Item<'a> {
            Line(String),
            Row(&'a StatModule, Vec<String>, Option<String>),
            Separator(&'a SeparatorModule),
        }

        let mut warnings = Vec::new();
        let mut items = Vec::new();

        for module in &self.modules {
            match module {
                Module::Colors(m) => {
                    let (c, spacer) = m.symbol.as_parts();
                    let blocks = [
                        c.black(),
                        c.red(),
                        c.green(),
                        c.yellow(),
                        c.blue(),
                        c.magenta(),
                        c.cyan(),
                        c.white(),
                    ];
                    items.push(Item::Line(format!(
                        "  {}",
                        blocks
                            .iter()
                            .map(|b| b.to_string())
                            .collect::<Vec<_>>()
                            .join(spacer)
                    )));
                }

                Module::Separator(m) => items.push(Item::Separator(m)),

                Module::Text(m) => items.extend(m.value.split('\n').map(|line| {
                    Item::Line(match &m.color {
                        Some(c) => c.apply(line),
                        None => line.to_string(),
                    })
                })),

                Module::Stat(m) => {
                    for values in rows(m, data) {
                        match self.resolve_format(m, &values) {
                            Ok(format) => {
                                // Text formats were checked when they were loaded.
                                if matches!(m.format, Some(Format::Function(_))) {
                                    for name in format.iter().flat_map(|f| unknown_specs(f)) {
                                        warnings.push(format!(
                                            "unknown '{name}' in the format of {}",
                                            m.place
                                        ));
                                    }
                                }
                                items.push(Item::Row(m, values, format));
                            }
                            Err(Some(reason)) => {
                                warnings.push(format!("format of {}: {reason}", m.place));
                            }
                            Err(None) => {}
                        }
                    }
                }
            }
        }

        // Rows need the label column, and separators the widest row, so each is
        // drawn once everything before it is known.
        let label_width = items
            .iter()
            .filter_map(|item| match item {
                Item::Row(m, _, Some(format)) if pads_label(format) => {
                    Some(visible_width(m.display_label()))
                }
                _ => None,
            })
            .max()
            .unwrap_or(0);

        for item in &mut items {
            if let Item::Row(m, values, format) = item {
                *item = Item::Line(draw_row(m, values, format.as_deref(), label_width));
            }
        }

        let max_width = items
            .iter()
            .map(|item| match item {
                Item::Line(text) => visible_width(text),
                _ => 0,
            })
            .max()
            .unwrap_or(0);

        let lines = items
            .into_iter()
            .map(|item| match item {
                Item::Line(text) => text,
                Item::Row(..) => unreachable!("rows were drawn above"),
                Item::Separator(m) => {
                    let template = m.value.as_deref().unwrap_or("{}");
                    let caps_width = visible_width(&template.replace("{}", ""));
                    let fill_width = match m.width {
                        WidthMode::Full => max_width.saturating_sub(caps_width),
                        WidthMode::Fit => 10usize.saturating_sub(caps_width),
                        WidthMode::Label => label_width,
                    };
                    let text = template.replace("{}", &m.fill.repeat(fill_width));
                    // Uncolored by default, to match the sides of a box drawn
                    // in the formats between two of these.
                    m.color.as_ref().map_or(text.clone(), |c| c.apply(&text))
                }
            })
            .collect();

        (lines, warnings)
    }
}

fn draw_row(m: &StatModule, values: &[String], format: Option<&str>, label_width: usize) -> String {
    let label = m.display_label();
    let icon = m.icon.as_deref().unwrap_or(" ");

    let prefix = if label.is_empty() || format.is_some_and(|f| f.contains("{label")) {
        if icon.trim().is_empty() {
            "".bold()
        } else {
            format!("{} ", icon).bold()
        }
    } else {
        let sep = m.separator.as_deref().unwrap_or(":");
        format!("{} {}{} ", icon, label, sep).bold()
    };

    let body = match format {
        Some(format) => format_output(format, m.thresholds(), values, label, label_width),
        None => {
            let text = match (&m.kind, values) {
                (StatKind::Memory | StatKind::Swap | StatKind::Disk, [used, total, percent]) => {
                    format!("{used} / {total} ({percent})")
                }
                (StatKind::Battery, [charge, status]) => format!("{charge} ({status})"),
                _ => values.first().cloned().unwrap_or_default(),
            };
            m.color.as_ref().map_or(text.clone(), |c| c.apply(&text))
        }
    };

    // A row is one line, whatever a command printed.
    format!("  {} {}", prefix, body).replace('\n', " ")
}

fn gib_stats(used_b: u64, total_b: u64) -> Vec<String> {
    let gib = |b: u64| b as f64 / (1024.0 * 1024.0 * 1024.0);
    let perc = if total_b > 0 {
        (used_b as f64 / total_b as f64) * 100.0
    } else {
        0.0
    };
    vec![
        format!("{:.2} GiB", gib(used_b)),
        format!("{:.2} GiB", gib(total_b)),
        format!("{:.0}%", perc),
    ]
}

#[cfg(test)]
mod tests {
    use super::*;

    fn plain(format: &str, label: &str) -> String {
        let out = format_output(format, [60.0, 80.0], &["42%".into()], label, 7);
        // Whether `colored` is on depends on which tests ran first.
        Regex::new("\x1b\\[[0-9;]*m")
            .unwrap()
            .replace_all(&out, "")
            .into_owned()
    }

    #[test]
    fn tokens_pad_to_the_label_column_or_a_fixed_width() {
        assert_eq!(plain("│ {label:blue:pad} │ {1}", "OS"), "│ OS      │ 42%");
        assert_eq!(plain("{label:pad:blue}|", "Display"), "Display|");
        assert_eq!(plain("{label:4}|{1:dynamic:5}|", "é"), "é   |42%  |");
        assert_eq!(plain("{label:#7aa2f7:pad}|{1:#abc}", "OS"), "OS     |42%");
        // Too long is left alone rather than cut.
        assert_eq!(plain("{label:2}|", "Kernel"), "Kernel|");
        // Not tokens, so not touched.
        assert_eq!(plain("{x:pad} {9:blue}", "OS"), "{x:pad} {9:blue}");
    }

    #[test]
    fn thresholds_can_count_down() {
        colored::control::set_override(true);
        let color = |thresholds, value: &str| {
            let out = format_output("{1:dynamic}", thresholds, &[value.into()], "", 0);
            out[..5].to_string()
        };
        let (green, yellow, red) = ("\x1b[32m", "\x1b[33m", "\x1b[31m");

        for (value, up, down) in [
            ("10%", green, red),
            ("20%", green, red),
            ("50%", green, yellow),
            ("60%", yellow, green),
            ("90%", red, green),
        ] {
            assert_eq!(color([60.0, 80.0], value), up, "{value} filling up");
            assert_eq!(color([50.0, 20.0], value), down, "{value} running out");
        }
    }

    #[test]
    fn only_meaningful_specs_are_known() {
        assert!(unknown_specs("{label:blue:pad} {1:dynamic:5} {x:y}").is_empty());
        assert_eq!(unknown_specs("{label:gren:pad} {1:pad}"), ["gren", "pad"]);
        assert_eq!(unknown_specs("{1:#7aa2f7:bright_red} {1:#12}"), ["#12"]);
    }
}
