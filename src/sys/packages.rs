use std::path::{Path, PathBuf};

type Counter = fn() -> Option<usize>;

/// The first package manager that has anything installed, as `count (name)`.
///
/// Each counter returns `None` when its database is absent or empty, so a
/// stray directory left by a foreign tool doesn't win with a zero.
pub fn detect_packages() -> String {
    let counters: [(&str, Counter); 6] = [
        ("pacman", || count_dirs(Path::new("/var/lib/pacman/local"))),
        ("dpkg", || count_in_file("/var/lib/dpkg/status", count_dpkg)),
        ("rpm", count_rpm),
        ("emerge", || count_emerge(Path::new("/var/db/pkg"))),
        ("apk", || count_in_file("/lib/apk/db/installed", count_apk)),
        ("xbps", || count_xbps(Path::new("/var/db/xbps"))),
    ];

    for (name, count) in counters {
        if let Some(n) = count().filter(|n| *n > 0) {
            return format!("{n} ({name})");
        }
    }

    if let Some(summary) = nix::summary() {
        return summary;
    }

    #[cfg(target_os = "macos")]
    {
        if let Ok(output) = std::process::Command::new("brew")
            .args(["list", "--formula"])
            .output()
        {
            if let Ok(text) = String::from_utf8(output.stdout) {
                let count = text.lines().filter(|l| !l.trim().is_empty()).count();
                if count > 0 {
                    return format!("{} (brew)", count);
                }
            }
        }
    }

    #[cfg(target_os = "windows")]
    {
        if let Ok(output) = std::process::Command::new("choco")
            .args(["list", "--local-only"])
            .output()
        {
            if let Ok(text) = String::from_utf8(output.stdout) {
                let count = text
                    .lines()
                    .filter(|l| !l.trim().is_empty() && !l.contains("packages installed"))
                    .count()
                    .saturating_sub(1); // Subtract header line
                if count > 0 {
                    return format!("{} (choco)", count);
                }
            }
        }
    }

    "Unknown".to_string()
}

fn subdirs(path: &Path) -> Option<impl Iterator<Item = PathBuf>> {
    Some(
        std::fs::read_dir(path)
            .ok()?
            .flatten()
            .map(|e| e.path())
            .filter(|p| p.is_dir()),
    )
}

fn count_dirs(path: &Path) -> Option<usize> {
    Some(subdirs(path)?.count())
}

fn count_in_file(path: &str, count: fn(&str) -> usize) -> Option<usize> {
    let bytes = std::fs::read(path).ok()?;
    Some(count(&String::from_utf8_lossy(&bytes)))
}

/// Removed packages that still have config files keep their stanza, so it is
/// the status that says whether one is installed, not its presence.
fn count_dpkg(status: &str) -> usize {
    status
        .lines()
        .filter(|l| l.starts_with("Status:") && l.ends_with(" installed"))
        .count()
}

/// One `P:<name>` line per package, among many other fields.
fn count_apk(installed: &str) -> usize {
    installed.lines().filter(|l| l.starts_with("P:")).count()
}

/// The rpm database is sqlite or bdb depending on the distro; only rpm itself
/// reads all of them.
fn count_rpm() -> Option<usize> {
    if !Path::new("/var/lib/rpm").exists() && !Path::new("/usr/lib/sysimage/rpm").exists() {
        return None;
    }
    let output = std::process::Command::new("rpm").arg("-qa").output().ok()?;
    Some(String::from_utf8_lossy(&output.stdout).lines().count())
}

/// Portage nests packages one level down: `<category>/<package>`.
fn count_emerge(root: &Path) -> Option<usize> {
    Some(subdirs(root)?.filter_map(|c| count_dirs(&c)).sum())
}

/// xbps keeps everything in one `pkgdb-<version>.plist`.
fn count_xbps(root: &Path) -> Option<usize> {
    let db = std::fs::read_dir(root).ok()?.flatten().find(|e| {
        let name = e.file_name();
        let name = name.to_string_lossy();
        name.starts_with("pkgdb-") && name.ends_with(".plist")
    })?;
    let text = std::fs::read_to_string(db.path()).ok()?;
    Some(text.matches("<key>pkgver</key>").count())
}

/// Nix has no list of installed packages, only the closure of each profile.
/// Walking that takes `nix-store` a few hundred milliseconds, which is most of
/// a fetch, but a store path is immutable: its count can be cached forever and
/// is looked up again only once the profile points somewhere new.
mod nix {
    use std::path::{Path, PathBuf};

    /// Bump the suffix if `is_package` changes, or old counts will stick.
    const CACHE_FILE: &str = "nix-packages-v1";

    pub fn summary() -> Option<String> {
        if !Path::new("/nix/store").exists() {
            return None;
        }

        let home = std::env::var_os("HOME").map(PathBuf::from);
        let user = std::env::var("USER").unwrap_or_default();

        let system = resolve("/run/current-system".as_ref())
            .or_else(|| resolve("/nix/var/nix/profiles/default".as_ref()));
        // Home Manager as a NixOS module installs to the per-user profile;
        // `nix profile` and standalone Home Manager use ~/.nix-profile.
        let per_user = (!user.is_empty())
            .then(|| resolve(&Path::new("/etc/profiles/per-user").join(user)))
            .flatten();
        let own = home.and_then(|h| resolve(&h.join(".nix-profile")));

        let cache_path = directories::ProjectDirs::from("", "", "nofetch")
            .map(|d| d.cache_dir().join(CACHE_FILE));
        let cached = cache_path
            .as_ref()
            .and_then(|p| std::fs::read_to_string(p).ok())
            .unwrap_or_default();

        let mut entries = String::new();
        let mut count = |path: Option<PathBuf>| -> usize {
            let Some(path) = path else { return 0 };
            let path = path.to_string_lossy();
            let Some(n) = lookup(&cached, &path).or_else(|| query(&path)) else {
                return 0;
            };
            entries.push_str(&format!("{path} {n}\n"));
            n
        };

        let system = count(system);
        let user = count(per_user) + count(own);

        // Only the live profiles are written back, so the file never grows.
        // Failing to write just means counting again next time.
        if entries != cached
            && let Some(path) = cache_path
            && let Some(dir) = path.parent()
        {
            let _ = std::fs::create_dir_all(dir).and_then(|()| std::fs::write(&path, &entries));
        }

        let parts: Vec<String> = [(system, "nix-system"), (user, "nix-user")]
            .into_iter()
            .filter(|(n, _)| *n > 0)
            .map(|(n, name)| format!("{n} ({name})"))
            .collect();
        (!parts.is_empty()).then(|| parts.join(", "))
    }

    /// Follow a profile link to its store path, if it leads to one.
    fn resolve(profile: &Path) -> Option<PathBuf> {
        std::fs::canonicalize(profile)
            .ok()
            .filter(|p| p.starts_with("/nix/store"))
    }

    pub(super) fn lookup(cache: &str, path: &str) -> Option<usize> {
        cache.lines().find_map(|line| {
            let (cached_path, n) = line.rsplit_once(' ')?;
            (cached_path == path).then(|| n.parse().ok())?
        })
    }

    fn query(path: &str) -> Option<usize> {
        let output = std::process::Command::new("nix-store")
            .args(["--query", "--requisites", path])
            .output()
            .ok()
            .filter(|o| o.status.success())?;
        let text = String::from_utf8_lossy(&output.stdout);
        Some(text.lines().filter(|l| is_package(l)).count())
    }

    /// A closure is full of things nobody would call a package: generated
    /// config files, wrappers, and the split outputs of packages already
    /// counted. Keep what carries a dotted version and isn't a side output.
    pub(super) fn is_package(store_path: &str) -> bool {
        const SIDE_OUTPUTS: [&str; 5] = ["-doc", "-man", "-info", "-dev", "-bin"];

        if SIDE_OUTPUTS.iter().any(|s| store_path.ends_with(s)) {
            return false;
        }

        store_path.split('-').skip(1).any(|part| {
            let rest = part.trim_start_matches(|c: char| c.is_ascii_digit());
            rest.len() < part.len()
                && rest
                    .strip_prefix('.')
                    .is_some_and(|r| r.starts_with(|c: char| c.is_ascii_digit()))
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn dpkg_skips_removed_packages() {
        let status = "Package: a\nStatus: install ok installed\n\n\
                      Package: b\nStatus: deinstall ok config-files\n\n\
                      Package: c\nStatus: hold ok installed\n\n\
                      Package: d\nStatus: install ok not-installed\n";
        assert_eq!(count_dpkg(status), 2);
    }

    #[test]
    fn apk_counts_packages_not_lines() {
        assert_eq!(count_apk("C:Q1\nP:musl\nV:1.2\n\nC:Q2\nP:zlib\nV:1.3\n"), 2);
    }

    #[test]
    fn nix_counts_versioned_main_outputs() {
        for yes in ["libsndfile-1.2.2", "perl5.42.3-Test-Fatal-0.017"] {
            assert!(nix::is_package(&format!("/nix/store/abc-{yes}")), "{yes}");
        }
        for no in [
            "libx11-1.8.14-man",
            "lowdown-3.0.1-dev",
            "nixos-build-vms",
            "SF-Pro-Display-Light.otf",
            "appimage-run-0-fhsenv-rootfs",
        ] {
            assert!(!nix::is_package(&format!("/nix/store/abc-{no}")), "{no}");
        }
    }

    #[test]
    fn nix_cache_matches_whole_paths() {
        let cache = "/nix/store/a-system 10\n/nix/store/b-user 20\n";
        assert_eq!(nix::lookup(cache, "/nix/store/b-user"), Some(20));
        assert_eq!(nix::lookup(cache, "/nix/store/b"), None);
    }
}
