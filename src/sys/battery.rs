/// Charge and status of each battery the machine runs on, such as
/// `("85%", "Charging")`. Empty on a desktop.
pub fn detect_batteries() -> Vec<(String, String)> {
    #[cfg(target_os = "linux")]
    {
        from_sysfs(std::path::Path::new("/sys/class/power_supply"))
    }

    #[cfg(target_os = "macos")]
    {
        std::process::Command::new("pmset")
            .args(["-g", "batt"])
            .output()
            .map(|out| parse_pmset(&String::from_utf8_lossy(&out.stdout)))
            .unwrap_or_default()
    }

    #[cfg(target_os = "windows")]
    {
        use windows_sys::Win32::System::Power::{GetSystemPowerStatus, SYSTEM_POWER_STATUS};

        const CHARGING: u8 = 8;
        const NO_BATTERY: u8 = 128;
        const UNKNOWN: u8 = 255;

        // SAFETY: the struct is plain integers, and the call only fills it in.
        let status = unsafe {
            let mut status: SYSTEM_POWER_STATUS = std::mem::zeroed();
            if GetSystemPowerStatus(&mut status) == 0 {
                return Vec::new();
            }
            status
        };
        if status.BatteryFlag == UNKNOWN
            || status.BatteryFlag & NO_BATTERY != 0
            || status.BatteryLifePercent == UNKNOWN
        {
            return Vec::new();
        }
        let state = if status.BatteryFlag & CHARGING != 0 {
            "Charging"
        } else if status.ACLineStatus == 1 {
            "Plugged in"
        } else {
            "Discharging"
        };
        vec![(format!("{}%", status.BatteryLifePercent), state.to_string())]
    }

    #[cfg(not(any(target_os = "linux", target_os = "macos", target_os = "windows")))]
    {
        Vec::new()
    }
}

#[cfg(target_os = "linux")]
fn from_sysfs(root: &std::path::Path) -> Vec<(String, String)> {
    let Ok(entries) = std::fs::read_dir(root) else {
        return Vec::new();
    };
    let mut supplies: Vec<_> = entries.flatten().map(|e| e.path()).collect();
    supplies.sort();

    supplies
        .iter()
        .filter_map(|supply| {
            let read = |file: &str| {
                std::fs::read_to_string(supply.join(file)).map(|s| s.trim().to_string())
            };
            // Wireless mice and headsets are here too, scoped to the device.
            if read("type").ok()? != "Battery" || read("scope").is_ok_and(|s| s == "Device") {
                return None;
            }
            let status = read("status").unwrap_or_else(|_| "Unknown".into());
            Some((format!("{}%", read("capacity").ok()?), status))
        })
        .collect()
}

/// ` -InternalBattery-0 (id=123)<tab>85%; discharging; 4:12 remaining present: true`
#[cfg(any(target_os = "macos", test))]
fn parse_pmset(text: &str) -> Vec<(String, String)> {
    text.lines()
        .filter(|line| line.contains("InternalBattery"))
        .filter_map(|line| {
            let mut fields = line.split('\t').nth(1)?.split(';').map(str::trim);
            let charge = fields.next().filter(|c| c.ends_with('%'))?;
            let mut status = fields.next()?.to_string();
            status.get_mut(..1)?.make_ascii_uppercase();
            Some((charge.to_string(), status))
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn pmset_reports_charge_and_status() {
        let text = "Now drawing from 'Battery Power'\n \
            -InternalBattery-0 (id=4522083)\t85%; discharging; 4:12 remaining present: true\n";
        assert_eq!(parse_pmset(text), [("85%".into(), "Discharging".into())]);
        assert_eq!(parse_pmset("Now drawing from 'AC Power'\n"), []);
    }

    #[cfg(target_os = "linux")]
    #[test]
    fn sysfs_skips_adapters_and_peripherals() {
        let root = std::env::temp_dir().join(format!("nofetch-battery-{}", std::process::id()));
        for (name, files) in [
            ("AC", &[("type", "Mains")][..]),
            (
                "BAT0",
                &[
                    ("type", "Battery"),
                    ("capacity", "85"),
                    ("status", "Charging"),
                ],
            ),
            (
                "hidpp_battery_0",
                &[("type", "Battery"), ("scope", "Device"), ("capacity", "50")],
            ),
        ] {
            std::fs::create_dir_all(root.join(name)).unwrap();
            for (file, content) in files {
                std::fs::write(root.join(name).join(file), format!("{content}\n")).unwrap();
            }
        }
        let found = from_sysfs(&root);
        std::fs::remove_dir_all(&root).unwrap();
        assert_eq!(found, [("85%".into(), "Charging".into())]);
    }
}
