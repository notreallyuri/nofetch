//! What nofetch was started from: the shell, and the terminal around it.

use sysinfo::{Pid, ProcessRefreshKind, ProcessesToUpdate, System};

const SHELLS: [&str; 16] = [
    "bash",
    "zsh",
    "fish",
    "nu",
    "elvish",
    "xonsh",
    "ion",
    "osh",
    "ysh",
    "dash",
    "ash",
    "ksh",
    "mksh",
    "tcsh",
    "pwsh",
    "powershell",
];

/// The shell nofetch was run from, else the login shell.
///
/// `$SHELL` is only the latter: it still says bash after typing `fish`.
pub fn detect_shell() -> String {
    running_shell()
        .or_else(|| {
            let path = std::env::var("SHELL").ok()?;
            let name = std::path::Path::new(&path).file_name()?;
            Some(name.to_string_lossy().into_owned())
        })
        .unwrap_or_else(|| "Unknown".to_string())
}

fn running_shell() -> Option<String> {
    let mut system = System::new();
    let mut pid = Pid::from_u32(std::process::id());

    // Something usually sits in between (timeout, sudo, a script's sh), but a
    // shell this far up didn't start us in any sense worth reporting.
    for _ in 0..8 {
        system.refresh_processes_specifics(
            ProcessesToUpdate::Some(&[pid]),
            false,
            ProcessRefreshKind::nothing().without_tasks(),
        );
        let process = system.process(pid)?;
        if let Some(shell) = shell_name(&process.name().to_string_lossy()) {
            return Some(shell);
        }
        pid = process.parent()?;
    }
    None
}

fn shell_name(process: &str) -> Option<String> {
    let name = process.to_lowercase();
    let name = name.strip_suffix(".exe").unwrap_or(&name);
    // Nix renames what it wraps: `.fish-wrapped`.
    let name = name
        .strip_prefix('.')
        .and_then(|n| n.strip_suffix("-wrapped"))
        .unwrap_or(name);

    // Only a shell on Windows, where nothing else says so.
    let known = SHELLS.contains(&name) || (cfg!(target_os = "windows") && name == "cmd");
    known.then(|| name.to_string())
}

/// The terminal's name, and its version if it gives one.
pub fn detect_terminal() -> (String, String) {
    terminal_from(|key| std::env::var(key).ok().filter(|v| !v.is_empty()))
}

/// `TERM` goes first where it names a terminal, because that terminal set it.
/// The other variables are inherited, so kitty opened from a Ghostty window
/// still has Ghostty's `TERM_PROGRAM`.
fn terminal_from(env: impl Fn(&str) -> Option<String>) -> (String, String) {
    let term = env("TERM").unwrap_or_default();
    let program = env("TERM_PROGRAM");

    let name = ["kitty", "ghostty", "alacritty", "foot", "wezterm", "rio"]
        .into_iter()
        .find(|name| term.split('-').any(|part| part == *name))
        .map(str::to_string)
        .or_else(|| program.clone())
        .or_else(|| env("WT_SESSION").map(|_| "Windows Terminal".into()))
        .or_else(|| env("KONSOLE_VERSION").map(|_| "konsole".into()))
        .or_else(|| env("VTE_VERSION").map(|_| "VTE".into()))
        .unwrap_or(if term.is_empty() {
            "Unknown".into()
        } else {
            term
        });

    let version = program
        .filter(|p| p.eq_ignore_ascii_case(&name))
        .and_then(|_| env("TERM_PROGRAM_VERSION"))
        .unwrap_or_default();

    (name, version)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn shells_are_recognized_through_wrappers() {
        assert_eq!(shell_name("fish").as_deref(), Some("fish"));
        assert_eq!(shell_name(".fish-wrapped").as_deref(), Some("fish"));
        assert_eq!(shell_name("pwsh.exe").as_deref(), Some("pwsh"));
        assert_eq!(shell_name("nofetch"), None);
        assert_eq!(shell_name("timeout"), None);
    }

    fn terminal(vars: &[(&str, &str)]) -> (String, String) {
        terminal_from(|key| {
            vars.iter()
                .find(|(k, _)| *k == key)
                .map(|(_, v)| v.to_string())
        })
    }

    #[test]
    fn term_beats_what_was_inherited() {
        let ghostty = [
            ("TERM", "xterm-ghostty"),
            ("TERM_PROGRAM", "ghostty"),
            ("TERM_PROGRAM_VERSION", "1.4.0"),
        ];
        assert_eq!(terminal(&ghostty), ("ghostty".into(), "1.4.0".into()));

        let mut nested = ghostty;
        nested[0].1 = "xterm-kitty";
        assert_eq!(terminal(&nested), ("kitty".into(), String::new()));
    }

    #[test]
    fn terminals_that_share_a_term_name_themselves_otherwise() {
        let term = ("TERM", "xterm-256color");
        assert_eq!(terminal(&[term, ("WT_SESSION", "x")]).0, "Windows Terminal");
        assert_eq!(terminal(&[term, ("TERM_PROGRAM", "vscode")]).0, "vscode");
        assert_eq!(terminal(&[term]).0, "xterm-256color");
        assert_eq!(terminal(&[]).0, "Unknown");
    }
}
