use std::{
    collections::{HashMap, HashSet},
    thread,
    time::SystemTime,
};
use sysinfo::{CpuRefreshKind, System};

mod battery;
mod displays;
mod gpu;
mod packages;
mod session;

use crate::{
    schema::{kind::StatKind, module::Module},
    sys::{
        battery::detect_batteries,
        displays::detect_displays,
        gpu::get_gpu_info,
        packages::detect_packages,
        session::{detect_shell, detect_terminal},
    },
};

#[derive(Default)]
pub struct SysData {
    pub user: String,
    pub host: String,
    pub os: String,
    pub os_age: String,
    pub kernel: String,
    pub uptime: String,
    pub shell: String,
    /// Name and version.
    pub terminal: (String, String),
    pub local_ip: Option<String>,

    pub mem_used_b: u64,
    pub mem_total_b: u64,
    pub swap_used_b: u64,
    pub swap_total_b: u64,
    /// Used and total bytes by path. Paths with nothing mounted are left out.
    pub disks: HashMap<String, (u64, u64)>,
    /// Charge and status of each.
    pub batteries: Vec<(String, String)>,

    pub cpu: String,
    pub packages: String,
    pub wm: String,
    pub displays: Vec<String>,
    pub gpu: String,
    pub gpu_driver: String,
}

/// Used and total bytes of the filesystem holding `path`.
///
/// Asking the kernel about the path itself beats matching it against the mount
/// table, and it separates free blocks from *available* ones: ext4 reserves 5%
/// for root, which counts as neither used nor available. `total - available`
/// would report that reserve as used space.
#[cfg(target_os = "linux")]
fn disk_usage(path: &str) -> Option<(u64, u64)> {
    if is_empty_mount_point(std::path::Path::new(path)) {
        return None;
    }

    let path = std::ffi::CString::new(path).ok()?;
    let mut stat = std::mem::MaybeUninit::<libc::statvfs>::uninit();
    // SAFETY: `path` is NUL-terminated, and `stat` is only read once statvfs
    // reports having filled it.
    let stat = unsafe {
        if libc::statvfs(path.as_ptr(), stat.as_mut_ptr()) != 0 {
            return None;
        }
        stat.assume_init()
    };
    // These fields are 32 bits wide on some targets.
    #[allow(clippy::unnecessary_cast)]
    let (blocks, free, size) = (
        stat.f_blocks as u64,
        stat.f_bfree as u64,
        stat.f_frsize as u64,
    );
    Some((blocks.saturating_sub(free) * size, blocks * size))
}

#[cfg(not(target_os = "linux"))]
fn disk_usage(path: &str) -> Option<(u64, u64)> {
    let disks = sysinfo::Disks::new_with_refreshed_list();
    let disk = disks
        .iter()
        .filter(|d| {
            if cfg!(target_os = "windows") {
                d.mount_point().to_string_lossy().starts_with(path)
            } else {
                std::path::Path::new(path).starts_with(d.mount_point())
            }
        })
        .max_by_key(|d| d.mount_point().as_os_str().len())?;
    let total = disk.total_space();
    Some((total.saturating_sub(disk.available_space()), total))
}

/// Whether `path` looks like the place for a drive that isn't there: an empty
/// folder on its parent's filesystem. Asking about one gets the parent's
/// numbers, so an unplugged drive would pass for a copy of `/`.
#[cfg(target_os = "linux")]
fn is_empty_mount_point(path: &std::path::Path) -> bool {
    use std::os::unix::fs::MetadataExt;

    let device = |p: &std::path::Path| std::fs::metadata(p).map(|m| m.dev()).ok();
    let Some(parent) = path.parent() else {
        return false;
    };
    device(path).is_some()
        && device(path) == device(parent)
        && std::fs::read_dir(path).is_ok_and(|mut entries| entries.next().is_none())
}

/// The address this machine has on its way to the internet.
///
/// Connecting a UDP socket sends nothing. It only makes the system pick a
/// route, and with it the address to send from. The targets are reserved for
/// documentation, so there is nobody there either.
fn detect_local_ip() -> Option<String> {
    [("0.0.0.0:0", "192.0.2.1:9"), ("[::]:0", "[2001:db8::1]:9")]
        .into_iter()
        .find_map(|(from, to)| {
            let socket = std::net::UdpSocket::bind(from).ok()?;
            socket.connect(to).ok()?;
            let ip = socket.local_addr().ok()?.ip();
            (!ip.is_loopback() && !ip.is_unspecified()).then(|| ip.to_string())
        })
}

/// `AMD Ryzen 5 5600X 6-Core Processor` -> `AMD Ryzen 5 5600X`
fn clean_cpu_brand(brand: &str) -> &str {
    let brand = brand.trim();
    brand
        .strip_suffix(" Processor")
        .and_then(|b| b.rsplit_once(' '))
        .filter(|(_, cores)| cores.ends_with("-Core"))
        .map_or(brand, |(name, _)| name)
}

pub fn gather_info(modules: &[Module]) -> SysData {
    let mut needs_cpu = false;
    let mut needs_mem = false;
    let mut needs_shell = false;
    let mut needs_battery = false;
    let mut needs_ip = false;
    let mut needs_gpu = false;
    let mut needs_pkgs = false;
    let mut needs_disp = false;
    let mut disk_targets = HashSet::new();

    for m in modules {
        if let Module::Stat(stat) = m {
            match stat.kind {
                StatKind::Cpu => needs_cpu = true,
                StatKind::Memory | StatKind::Swap => needs_mem = true,
                StatKind::Shell => needs_shell = true,
                StatKind::Battery => needs_battery = true,
                StatKind::LocalIp => needs_ip = true,
                StatKind::Gpu | StatKind::GpuDriver => needs_gpu = true,
                StatKind::Packages => needs_pkgs = true,
                StatKind::Display => needs_disp = true,
                StatKind::Disk => {
                    let default_path = if cfg!(target_os = "windows") {
                        "C:\\"
                    } else {
                        "/"
                    };
                    disk_targets.insert(stat.path.as_deref().unwrap_or(default_path).to_string());
                }
                _ => {}
            }
        }
    }

    let mut sys = System::new();

    if needs_cpu {
        sys.refresh_cpu_specifics(CpuRefreshKind::everything());
    }
    if needs_mem {
        sys.refresh_memory();
    }

    let user = std::env::var("USER")
        .or_else(|_| std::env::var("USERNAME"))
        .unwrap_or_else(|_| "user".into());
    let host = System::host_name().unwrap_or_default();
    let os = System::name().unwrap_or_default();
    let kernel = System::kernel_version().unwrap_or_default();
    let uptime_secs = System::uptime();
    let uptime = format!("{}h {}m", uptime_secs / 3600, (uptime_secs % 3600) / 60);

    let mem_used_b = sys.used_memory();
    let mem_total_b = sys.total_memory();

    let cpu = if needs_cpu {
        let live_mhz = sys.cpus().first().map(|c| c.frequency()).unwrap_or(0);
        let live_ghz = live_mhz as f64 / 1000.0;
        sys.cpus()
            .first()
            .map(|c| format!("{} @ {:.2} GHz", clean_cpu_brand(c.brand()), live_ghz))
            .unwrap_or_else(|| "Unknown CPU".into())
    } else {
        "".into()
    };

    let os_age = std::fs::metadata("/")
        .and_then(|m| m.created())
        .map(|created| {
            let secs = SystemTime::now()
                .duration_since(created)
                .unwrap_or_default()
                .as_secs();
            format!("{} days", secs / 86400)
        })
        .unwrap_or_else(|_| "Unknown".into());

    let wm = std::env::var("XDG_CURRENT_DESKTOP")
        .or_else(|_| std::env::var("DESKTOP_SESSION"))
        .unwrap_or_else(|_| {
            if cfg!(target_os = "windows") {
                "Explorer".to_string()
            } else {
                "Unknown".to_string()
            }
        });

    let shell = if needs_shell {
        detect_shell()
    } else {
        String::new()
    };
    let batteries = if needs_battery {
        detect_batteries()
    } else {
        Vec::new()
    };
    let local_ip = needs_ip.then(detect_local_ip).flatten();

    let (gpu, gpu_driver, displays, packages, disks) = thread::scope(|s| {
        let gpu_t = needs_gpu.then(|| s.spawn(get_gpu_info));
        let display_t = needs_disp.then(|| s.spawn(detect_displays));
        let pkg_t = needs_pkgs.then(|| s.spawn(detect_packages));
        let disk_t = (!disk_targets.is_empty()).then(|| {
            let targets = disk_targets.clone();
            s.spawn(move || {
                targets
                    .into_iter()
                    .filter_map(|target| disk_usage(&target).map(|usage| (target, usage)))
                    .collect::<HashMap<_, _>>()
            })
        });

        let (gpu, gpu_driver) = gpu_t
            .map(|t| {
                t.join()
                    .unwrap_or_else(|_| ("Unknown GPU".into(), "Unknown".into()))
            })
            .unwrap_or_else(|| ("".into(), "".into()));
        let displays = display_t
            .map(|t| t.join().unwrap_or_default())
            .unwrap_or_default();
        let packages = pkg_t
            .map(|t| t.join().unwrap_or_else(|_| "".into()))
            .unwrap_or_else(|| "".into());
        let disks = disk_t
            .map(|t| t.join().unwrap_or_default())
            .unwrap_or_default();

        (gpu, gpu_driver, displays, packages, disks)
    });

    SysData {
        user,
        host,
        os,
        os_age,
        kernel,
        shell,
        uptime,
        cpu,
        packages,
        wm,
        displays,
        gpu,
        gpu_driver,
        disks,
        mem_total_b,
        mem_used_b,
        swap_used_b: sys.used_swap(),
        swap_total_b: sys.total_swap(),
        batteries,
        terminal: detect_terminal(),
        local_ip,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[cfg(target_os = "linux")]
    #[test]
    fn a_drive_that_is_not_there_has_no_usage() {
        assert!(disk_usage("/").is_some());
        assert_eq!(disk_usage("/nonexistent/drive"), None);

        let mount_point = std::env::temp_dir().join(format!("nofetch-disk-{}", std::process::id()));
        std::fs::create_dir(&mount_point).unwrap();
        let empty = disk_usage(mount_point.to_str().unwrap());
        std::fs::write(mount_point.join("file"), "").unwrap();
        let used = disk_usage(mount_point.to_str().unwrap());
        std::fs::remove_dir_all(&mount_point).unwrap();

        assert_eq!(empty, None);
        assert!(used.is_some(), "a folder with files is worth asking about");
    }

    #[test]
    fn core_counts_are_dropped_from_any_ryzen() {
        for (raw, clean) in [
            ("AMD Ryzen 5 5600X 6-Core Processor ", "AMD Ryzen 5 5600X"),
            ("AMD Ryzen 9 9950X 16-Core Processor", "AMD Ryzen 9 9950X"),
            ("Intel(R) Core(TM) i7-9700K", "Intel(R) Core(TM) i7-9700K"),
            ("Some Processor", "Some Processor"),
        ] {
            assert_eq!(clean_cpu_brand(raw), clean);
        }
    }
}
