use std::path::Path;
use std::time::Instant;

use clap::Parser;
use colored::Colorize;
use config::ConfigError;
use render::Layout;
use schema::color::FetchColor;

pub mod config;
pub mod lua;
pub mod render;
pub mod schema;
pub mod sys;

#[derive(Parser)]
#[command(
    version,
    about = "A system fetch: Lua-configured modules drawn beside a terminal logo.",
    after_long_help = LONG_HELP
)]
struct Args {
    /// Config to load, by name
    ///
    /// Resolved as `<config dir>/<NAME>.lua`. A missing config is an error,
    /// and nofetch lists the ones it did find.
    #[arg(short, long, value_name = "NAME", default_value = config::DEFAULT_NAME)]
    config: String,

    /// Logo to draw, by name, or `auto` to guess from the OS
    ///
    /// Resolved under `<config dir>/arts/`: `.txt` draws as ASCII, `.png`,
    /// `.jpg`, `.webp` and `.gif` draw as images. Overrides `art.name` in the config.
    #[arg(short, long, value_name = "NAME", default_value = "auto")]
    art: String,

    /// Paint ASCII art in a single color, overriding the config
    ///
    /// A name such as `blue` or `bright_blue`, or hex such as `7aa2f7`. Only
    /// affects ASCII logos — image art carries its own colors.
    #[arg(short = 'C', long, value_name = "COLOR", value_parser = FetchColor::parse_arg)]
    color: Option<FetchColor>,

    /// Draw animated art as a single still frame
    ///
    /// Only changes anything where nofetch would otherwise have to drive the
    /// frames itself and block until interrupted. See ANIMATION below.
    #[arg(short = 'A', long, alias = "no-anim")]
    no_animation: bool,

    /// Print how long the run took
    #[arg(short, long)]
    performance: bool,
}

const LONG_HELP: &str = "\
FILES:
  Config and art live in ~/.config/nothings, or %APPDATA%\\nothings on Windows:
    nofetch.lua          the config --config names, alongside any others
    arts/<name>.txt      ASCII logos, also read from arts/logos/
    arts/<name>.gif      image logos: .png, .jpg, .webp and .gif

  With --art auto (the default) the logo is guessed from the OS, and a built-in
  one is drawn if nothing matches — so a fresh install still renders. A logo
  asked for by name has to exist.

COLORS:
  $1 to $9 in an ASCII logo switch to that color of the palette, as in fastfetch,
  and $$ is a literal dollar. A logo without markers is drawn in the first color.
  The palette is art.colors if set, else the logo's own for a fastfetch logo,
  else one that suits the OS.

NARROW TERMINALS:
  When the logo and the info don't fit side by side, nofetch looks for
  arts/<name>_small, then draws the info below the logo, then drops the logo.

ANIMATION:
  GIF art is handed to the terminal to animate wherever the protocol allows it,
  and nofetch exits immediately:
    kitty                                     kitty graphics frames
    WezTerm, iTerm2, mintty, rio, Warp,
    Konsole                                   iTerm2 protocol

  Everywhere else — Ghostty included — nothing native exists, so nofetch flips
  the frames itself and blocks until Ctrl-C. The info column is already on
  screen by then, but the prompt does not come back. Pass --no-animation (-A)
  to draw the first frame and exit.

ENVIRONMENT:
  NOFETCH_KITTY=0|1|full   override kitty graphics detection: off, graphics, or
                           graphics plus terminal-driven animation
";

fn main() {
    // Rust ignores SIGPIPE, which turns `nofetch | head` into a panic. Exit
    // quietly like any other command-line tool instead.
    #[cfg(unix)]
    // SAFETY: restores the default disposition before any threads exist.
    unsafe {
        libc::signal(libc::SIGPIPE, libc::SIG_DFL);
    }

    let start_time = Instant::now();
    let args = Args::parse();

    let config = match config::load_config(&args.config) {
        Ok(config) => config,
        Err(ConfigError::NotFound) => {
            not_found("Config", &args.config, &config::available_configs())
        }
        Err(ConfigError::Invalid(e)) => {
            eprintln!("  {} Config '{}': {e}", "󰅙".red(), args.config.bold());
            std::process::exit(1);
        }
    };

    let data = sys::gather_info(&config.modules);

    // Whether the logo was asked for by name (CLI flag or `art.name`) or merely
    // guessed from the OS. A missing named logo is an error; a missing guess
    // falls back to the built-in one so a fresh install still renders.
    let (art_name, art_explicit) = {
        if args.art != "auto" && !args.art.trim().is_empty() {
            (args.art.clone(), true)
        } else if let Some(art_config) = &config.art
            && let Some(fixed_name) = &art_config.name
            && !fixed_name.trim().is_empty()
        {
            (fixed_name.clone(), true)
        } else if data.os.to_lowercase() == "darwin" {
            ("macos".to_string(), false)
        } else {
            (
                data.os
                    .to_lowercase()
                    .replace(" linux", "")
                    .replace(" ", ""),
                false,
            )
        }
    };

    let (info_lines, warnings) = config.generate(&data);

    for warning in config.warnings.iter().chain(&warnings) {
        eprintln!(
            "  {} Config '{}': {warning}",
            "󰀦".yellow(),
            args.config.bold()
        );
    }

    let art_path = config::get_art_path(&art_name);

    let columns = render::terminal_columns();

    // By the file's name rather than the one asked for: `-a fedora.txt` is
    // still the Fedora logo.
    let palette = |path: Option<&Path>| match &args.color {
        Some(color) => vec![color.clone()],
        None => {
            let logo = path.and_then(|p| p.file_stem()?.to_str());
            config.palette(logo.unwrap_or_default(), &data.os)
        }
    };
    let load = |path: &Path| {
        let raw = config::load_ascii(path).unwrap_or_else(|e| {
            eprintln!("  {} Art {}: {e}", "󰅙".red(), path.display());
            std::process::exit(1);
        });
        config::colorize_ascii(raw, &palette(Some(path)))
    };

    match art_path {
        Some(path) if config::is_image(&path) => {
            render::draw_with_image(&path, &info_lines, !args.no_animation, columns);
        }
        Some(path) => {
            let mut logo = load(&path);
            let mut layout = Layout::choose(render::width(&logo), &info_lines, columns);

            // Only where it makes the difference: a small logo above the info
            // is no better than the full one.
            if layout != Layout::Beside
                && let Some(small) = config::small_variant(&path).map(|p| load(&p))
            {
                let small_layout = Layout::choose(render::width(&small), &info_lines, columns);
                if small_layout < layout {
                    (logo, layout) = (small, small_layout);
                }
            }
            render::draw(&logo, &info_lines, layout);
        }
        None if art_explicit => not_found("Art", &art_name, &config::available_arts()),
        None => {
            let logo = config::colorize_ascii(config::default_ascii(), &palette(None));
            let layout = Layout::choose(render::width(&logo), &info_lines, columns);
            render::draw(&logo, &info_lines, layout);
        }
    }

    if args.performance {
        let duration = start_time.elapsed();
        println!("\n  {} Finished in: {:?}", "󱫐".yellow(), duration);
    }
}

fn not_found(kind: &str, name: &str, available: &[String]) -> ! {
    eprintln!("  {} {} '{}' not found.", "󰅙".red(), kind, name.bold());

    if available.is_empty() {
        eprintln!(
            "  {} Nothing to choose from in {}",
            "󰌵".blue(),
            config::get_config_path().display()
        );
    } else {
        eprintln!(
            "  {} Available: {}",
            "󰌵".blue(),
            available.join(", ").cyan()
        );
    }

    std::process::exit(1);
}
