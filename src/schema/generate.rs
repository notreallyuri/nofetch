use super::{
    Schema,
    color::FetchColor,
    kind::StatKind,
    module::{Module, WidthMode},
};
use crate::{render::visible_width, sys::SysData};
use colored::Colorize;
use regex::Regex;
use std::sync::OnceLock;

static TOKEN_REGEX: OnceLock<Regex> = OnceLock::new();

fn token_regex() -> &'static Regex {
    TOKEN_REGEX.get_or_init(|| Regex::new(r"\{(\w+)((?::\w+)*)\}").unwrap())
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
                name => FetchColor::from_str_name(name)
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
    format: Option<&str>,
    thresholds: Option<[f64; 2]>,
    values: &[String],
    label: &str,
    label_width: usize,
) -> String {
    let output = format.unwrap_or("{1}");
    let [thresh_med, thresh_max] = thresholds.unwrap_or([60.0, 80.0]);

    token_regex()
        .replace_all(output, |caps: &regex::Captures| {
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
                            Ok(n) if n >= thresh_max => val.red().to_string(),
                            Ok(n) if n >= thresh_med => val.yellow().to_string(),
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

impl Schema {
    pub fn generate(&self, data: &SysData) -> Vec<String> {
        enum PreRendered<'a> {
            Line(String),
            Separator(&'a super::module::SeparatorModule),
        }

        let mut pre_render: Vec<PreRendered> = Vec::new();
        let mut max_width: usize = 0;

        let label_width = self
            .modules
            .iter()
            .filter_map(|module| match module {
                Module::Stat(m) if m.format.as_deref().is_some_and(pads_label) => {
                    Some(visible_width(m.display_label()))
                }
                _ => None,
            })
            .max()
            .unwrap_or(0);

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
                    let text = format!(
                        "  {}",
                        blocks
                            .iter()
                            .map(|b| b.to_string())
                            .collect::<Vec<_>>()
                            .join(spacer)
                    );
                    max_width = max_width.max(visible_width(&text));
                    pre_render.push(PreRendered::Line(text));
                }

                Module::Separator(m) => {
                    pre_render.push(PreRendered::Separator(m));
                }

                Module::Text(m) => {
                    let text = match &m.color {
                        Some(c) => c.apply(&m.value),
                        None => m.value.clone(),
                    };
                    max_width = max_width.max(visible_width(&text));
                    pre_render.push(PreRendered::Line(text));
                }

                Module::Stat(m) => {
                    let display_label = m.display_label();
                    let icon = m.icon.as_deref().unwrap_or(" ");
                    let value_color = m.color.as_ref();

                    let label_in_format = m.format.as_deref().is_some_and(|f| f.contains("{label"));

                    let plain_label = if label_in_format || display_label.is_empty() {
                        if icon.trim().is_empty() {
                            "".bold()
                        } else {
                            format!("{} ", icon).bold()
                        }
                    } else {
                        let sep = m.separator.as_deref().unwrap_or(":");
                        format!("{} {}{} ", icon, display_label, sep).bold()
                    };

                    let mut push_line = |stats: Vec<String>, default_fmt: Option<String>| {
                        let body = if let Some(fmt) = default_fmt {
                            match value_color {
                                Some(c) => c.apply(&fmt),
                                None => fmt,
                            }
                        } else {
                            format_output(
                                m.format.as_deref(),
                                m.thresholds,
                                &stats,
                                display_label,
                                label_width,
                            )
                        };
                        let text = format!("  {} {}", plain_label, body);
                        max_width = max_width.max(visible_width(&text));
                        pre_render.push(PreRendered::Line(text));
                    };

                    match &m.kind {
                        StatKind::Title => {
                            push_line(vec![data.user.clone(), data.host.clone()], None);
                        }
                        StatKind::Os => {
                            push_line(vec![data.os.clone(), data.kernel.clone()], None);
                        }
                        StatKind::Display => {
                            for monitor in &data.displays {
                                push_line(vec![monitor.clone()], None);
                            }
                        }
                        StatKind::Memory => {
                            let (used, total, perc) = gib_stats(data.mem_used_b, data.mem_total_b);
                            let stats = vec![used, total, perc];
                            let default_fmt = m
                                .format
                                .is_none()
                                .then(|| format!("{} / {} ({})", stats[0], stats[1], stats[2]));
                            push_line(stats, default_fmt);
                        }
                        StatKind::Disk => {
                            let default_path = if cfg!(target_os = "windows") {
                                "C:\\"
                            } else {
                                "/"
                            };
                            let target = m.path.as_deref().unwrap_or(default_path);

                            let (used, total) = data.disks.get(target).copied().unwrap_or((0, 0));

                            let (used_str, total_str, perc_str) = gib_stats(used, total);
                            let stats = vec![used_str, total_str, perc_str];
                            let default_fmt = m
                                .format
                                .is_none()
                                .then(|| format!("{} / {} ({})", stats[0], stats[1], stats[2]));
                            push_line(stats, default_fmt);
                        }
                        kind => {
                            let stat: &str = match kind {
                                StatKind::Kernel => &data.kernel,
                                StatKind::Shell => &data.shell,
                                StatKind::Uptime => &data.uptime,
                                StatKind::Cpu => &data.cpu,
                                StatKind::Gpu => &data.gpu,
                                StatKind::GpuDriver => &data.gpu_driver,
                                StatKind::Packages => &data.packages,
                                StatKind::Wm => &data.wm,
                                StatKind::OsAge => &data.os_age,
                                _ => "",
                            };
                            push_line(vec![stat.to_string()], None);
                        }
                    }
                }
            }
        }

        pre_render
            .into_iter()
            .map(|item| match item {
                PreRendered::Line(text) => text,
                PreRendered::Separator(m) => {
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
            .collect()
    }
}

fn gib_stats(used_b: u64, total_b: u64) -> (String, String, String) {
    let gib = |b: u64| b as f64 / (1024.0 * 1024.0 * 1024.0);
    let perc = if total_b > 0 {
        (used_b as f64 / total_b as f64) * 100.0
    } else {
        0.0
    };
    (
        format!("{:.2} GiB", gib(used_b)),
        format!("{:.2} GiB", gib(total_b)),
        format!("{:.0}%", perc),
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    fn plain(format: &str, label: &str) -> String {
        let out = format_output(Some(format), None, &["42%".into()], label, 7);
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
        // Too long is left alone rather than cut.
        assert_eq!(plain("{label:2}|", "Kernel"), "Kernel|");
        // Not tokens, so not touched.
        assert_eq!(plain("{x:pad} {9:blue}", "OS"), "{x:pad} {9:blue}");
    }

    #[test]
    fn only_meaningful_specs_are_known() {
        assert!(unknown_specs("{label:blue:pad} {1:dynamic:5} {x:y}").is_empty());
        assert_eq!(unknown_specs("{label:gren:pad} {1:pad}"), ["gren", "pad"]);
    }
}
