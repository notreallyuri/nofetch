pub fn get_gpu_info() -> (String, String) {
    #[cfg(target_os = "linux")]
    {
        linux_gpu::get()
    }

    #[cfg(target_os = "macos")]
    {
        let out = std::process::Command::new("system_profiler")
            .arg("SPDisplaysDataType")
            .output()
            .ok()
            .and_then(|out| String::from_utf8(out.stdout).ok())
            .unwrap_or_default();

        let mut gpu = "Unknown GPU".to_string();
        for line in out.lines() {
            if line.contains("Chipset Model:") {
                gpu = line.split(':').next_back().unwrap_or("").trim().to_string();
                break;
            }
        }

        (gpu, "Metal".to_string())
    }

    #[cfg(target_os = "windows")]
    {
        windows_gpu::get()
    }

    #[cfg(not(any(target_os = "linux", target_os = "macos", target_os = "windows")))]
    {
        ("Unknown GPU".to_string(), "Unknown".to_string())
    }
}

/// Windows keeps one registry key per display adapter under the display class
/// GUID, numbered 0000, 0001, … Which number the card you are looking at got is
/// down to install order, so instead of guessing we ask the desktop which
/// adapter is drawing it: EnumDisplayDevicesW hands back that adapter's own
/// registry path in DeviceKey.
#[cfg(target_os = "windows")]
mod windows_gpu {
    use std::ffi::c_void;
    use windows_sys::Win32::Graphics::Gdi::{DISPLAY_DEVICEW, EnumDisplayDevicesW};
    use windows_sys::Win32::System::Registry::{HKEY_LOCAL_MACHINE, RRF_RT_REG_SZ, RegGetValueW};

    const ATTACHED_TO_DESKTOP: u32 = 0x0000_0001;
    const PRIMARY_DEVICE: u32 = 0x0000_0004;
    const ERROR_SUCCESS: u32 = 0;
    const CLASS_KEY: &str =
        r"SYSTEM\CurrentControlSet\Control\Class\{4d36e968-e325-11ce-bfc1-08002be10318}";
    const BASIC_ADAPTER: &str = "microsoft basic display adapter";

    pub fn get() -> (String, String) {
        if let Some((name, subkey)) = active_adapter() {
            let desc = reg_string(&subkey, "DriverDesc").unwrap_or(name);
            let version =
                reg_string(&subkey, "DriverVersion").unwrap_or_else(|| "WDDM".to_string());
            return (desc, version);
        }
        scan_class_keys()
    }

    fn wide(s: &str) -> Vec<u16> {
        s.encode_utf16().chain(std::iter::once(0)).collect()
    }

    fn from_wide(buf: &[u16]) -> String {
        let end = buf.iter().position(|&c| c == 0).unwrap_or(buf.len());
        String::from_utf16_lossy(&buf[..end]).trim().to_string()
    }

    fn reg_string(subkey: &str, value: &str) -> Option<String> {
        let subkey = wide(subkey);
        let value = wide(value);
        let mut size: u32 = 0;

        unsafe {
            // first call sizes the buffer, second one fills it
            if RegGetValueW(
                HKEY_LOCAL_MACHINE,
                subkey.as_ptr(),
                value.as_ptr(),
                RRF_RT_REG_SZ,
                std::ptr::null_mut(),
                std::ptr::null_mut(),
                &mut size,
            ) != ERROR_SUCCESS
                || size == 0
            {
                return None;
            }

            let mut buf = vec![0u16; (size as usize).div_ceil(2)];
            if RegGetValueW(
                HKEY_LOCAL_MACHINE,
                subkey.as_ptr(),
                value.as_ptr(),
                RRF_RT_REG_SZ,
                std::ptr::null_mut(),
                buf.as_mut_ptr() as *mut c_void,
                &mut size,
            ) != ERROR_SUCCESS
            {
                return None;
            }

            let s = from_wide(&buf);
            (!s.is_empty()).then_some(s)
        }
    }

    /// `\Registry\Machine\System\…\0001` -> `System\…\0001`, keeping the case
    /// the registry gave us.
    fn device_key_to_subkey(device_key: &str) -> Option<String> {
        const PREFIX: &str = r"\registry\machine\";
        let rest = device_key.to_ascii_lowercase();
        let rest = rest.strip_prefix(PREFIX)?;
        Some(device_key[device_key.len() - rest.len()..].to_string())
    }

    /// The adapter drawing the desktop, preferring the primary one. Returns its
    /// name and the registry subkey holding its driver details.
    fn active_adapter() -> Option<(String, String)> {
        let mut fallback = None;

        unsafe {
            let mut i = 0;
            let mut device: DISPLAY_DEVICEW = std::mem::zeroed();
            device.cb = std::mem::size_of::<DISPLAY_DEVICEW>() as u32;

            while EnumDisplayDevicesW(std::ptr::null(), i, &mut device, 0) != 0 {
                i += 1;

                if device.StateFlags & ATTACHED_TO_DESKTOP == 0 {
                    continue;
                }
                let Some(subkey) = device_key_to_subkey(&from_wide(&device.DeviceKey)) else {
                    continue;
                };
                let found = (from_wide(&device.DeviceString), subkey);

                if device.StateFlags & PRIMARY_DEVICE != 0 {
                    return Some(found);
                }
                fallback.get_or_insert(found);
            }
        }

        fallback
    }

    /// Nothing is attached to the desktop — a service, an RDP session, a
    /// headless box. Walk the class keys and take the first adapter that isn't
    /// the placeholder driver Windows installs when it has nothing better.
    fn scan_class_keys() -> (String, String) {
        for i in 0..16 {
            let subkey = format!("{}\\{:04}", CLASS_KEY, i);
            let Some(desc) = reg_string(&subkey, "DriverDesc") else {
                continue;
            };
            if desc.to_ascii_lowercase() == BASIC_ADAPTER {
                continue;
            }
            let version =
                reg_string(&subkey, "DriverVersion").unwrap_or_else(|| "WDDM".to_string());
            return (desc, version);
        }

        ("Unknown GPU".to_string(), "WDDM".to_string())
    }
}

#[cfg(target_os = "linux")]
mod linux_gpu {
    use std::path::{Path, PathBuf};

    /// Where pci.ids lives. Nix has no fixed path for it, so the flake bakes
    /// one in at build time.
    const PCI_IDS: [Option<&str>; 3] = [
        option_env!("NOFETCH_PCI_IDS"),
        Some("/usr/share/hwdata/pci.ids"),
        Some("/usr/share/misc/pci.ids"),
    ];

    /// libdrm's list of AMD marketing names, found the same way.
    const AMDGPU_IDS: [Option<&str>; 2] = [
        option_env!("NOFETCH_AMDGPU_IDS"),
        Some("/usr/share/libdrm/amdgpu.ids"),
    ];

    fn read_first(paths: &[Option<&str>]) -> Option<String> {
        paths
            .iter()
            .flatten()
            .find_map(|p| std::fs::read_to_string(p).ok())
    }

    pub fn get() -> (String, String) {
        let Some(device) = primary_card() else {
            return from_lspci(None).unwrap_or_else(|| ("Unknown GPU".into(), "Unknown".into()));
        };

        let driver = std::fs::read_link(device.join("driver"))
            .ok()
            .and_then(|p| p.file_name().map(|n| n.to_string_lossy().into_owned()))
            .unwrap_or_else(|| "Unknown".into());

        (
            name(&device).unwrap_or_else(|| "Unknown GPU".into()),
            driver,
        )
    }

    /// The card the firmware booted on, else the lowest-numbered one.
    /// `read_dir` order is arbitrary, so taking its first entry would let a
    /// hybrid machine report a different GPU from one boot to the next.
    fn primary_card() -> Option<PathBuf> {
        std::fs::read_dir("/sys/class/drm")
            .ok()?
            .flatten()
            .filter_map(|entry| {
                let name = entry.file_name();
                let index: u32 = name.to_str()?.strip_prefix("card")?.parse().ok()?;
                let device = entry.path().join("device");
                let boot =
                    std::fs::read_to_string(device.join("boot_vga")).is_ok_and(|v| v.trim() == "1");
                Some((!boot, index, device))
            })
            .min()
            .map(|(_, _, device)| device)
    }

    fn name(device: &Path) -> Option<String> {
        let uevent = std::fs::read_to_string(device.join("uevent")).ok()?;
        let field = |key: &str| {
            uevent
                .lines()
                .find_map(|l| l.strip_prefix(key)?.strip_prefix('='))
        };

        let (vendor, id) = field("PCI_ID")?.split_once(':')?;
        let (vendor, id) = (vendor.to_ascii_lowercase(), id.to_ascii_lowercase());
        let slot = field("PCI_SLOT_NAME");

        let found = (vendor == "1002")
            .then(|| amd_name(device, &id))
            .flatten()
            .or_else(|| lookup(&read_first(&PCI_IDS)?, &vendor, &id).map(bracketed))
            .or_else(|| from_lspci(Some(slot?)).map(|(name, _)| name));

        let Some(found) = found else {
            return Some(format!("GPU [PCI {}]", field("PCI_ID")?.to_uppercase()));
        };
        Some(match placement(device, &vendor, slot) {
            Some(tag) => format!("{found} [{tag}]"),
            None => found,
        })
    }

    /// AMD ships several models under one PCI id, told apart by revision only.
    /// pci.ids doesn't record revisions and lists them all in a single name.
    fn amd_name(device: &Path, id: &str) -> Option<String> {
        let revision = std::fs::read_to_string(device.join("revision")).ok()?;
        let revision = u32::from_str_radix(revision.trim().trim_start_matches("0x"), 16).ok()?;
        lookup_amd(&read_first(&AMDGPU_IDS)?, id, revision).map(str::to_string)
    }

    /// `7590,\tC0,\tAMD Radeon RX 9060 XT`
    fn lookup_amd<'a>(ids: &'a str, device: &str, revision: u32) -> Option<&'a str> {
        ids.lines().find_map(|line| {
            let mut fields = line.splitn(3, ',').map(str::trim);
            let matches = fields.next()?.eq_ignore_ascii_case(device)
                && u32::from_str_radix(fields.next()?, 16) == Ok(revision);
            matches.then(|| fields.next())?
        })
    }

    /// Integrated or discrete, where there is a reliable way to tell.
    fn placement(device: &Path, vendor: &str, slot: Option<&str>) -> Option<&'static str> {
        let integrated = match vendor {
            "10de" => false,
            // Intel's iGPU sits on the root bus; its cards are behind a bridge.
            "8086" => slot?.starts_with("0000:00:"),
            // amdgpu exposes a northbridge voltage (in1) on APUs only.
            "1002" => std::fs::read_dir(device.join("hwmon"))
                .ok()?
                .flatten()
                .any(|e| e.path().join("in1_input").exists()),
            _ => return None,
        };
        Some(if integrated { "Integrated" } else { "Discrete" })
    }

    /// `Navi 44 [Radeon RX 9060 XT]` -> `Radeon RX 9060 XT`
    fn bracketed(name: &str) -> String {
        name.split_once('[')
            .and_then(|(_, rest)| rest.split_once(']'))
            .map_or(name, |(inner, _)| inner)
            .to_string()
    }

    fn lookup<'a>(ids: &'a str, vendor: &str, device: &str) -> Option<&'a str> {
        ids.lines()
            .skip_while(|l| !l.starts_with(vendor))
            .skip(1)
            .take_while(|l| l.is_empty() || l.starts_with(['\t', '#']))
            .filter_map(|l| l.strip_prefix('\t'))
            .find_map(|l| l.strip_prefix(device))
            .map(str::trim)
    }

    /// Name and driver of the GPU in `slot`, or of the first one listed.
    fn from_lspci(slot: Option<&str>) -> Option<(String, String)> {
        let mut command = std::process::Command::new("lspci");
        command.arg("-k");
        if let Some(slot) = slot {
            command.args(["-s", slot]);
        }
        let output = command.output().ok()?;
        parse_lspci(&String::from_utf8_lossy(&output.stdout))
    }

    fn parse_lspci(text: &str) -> Option<(String, String)> {
        let mut lines = text.lines().skip_while(|l| {
            !["VGA", "3D", "Display controller"]
                .iter()
                .any(|k| l.contains(k))
        });

        let (_, description) = lines.next()?.split_once(": ")?;
        // The vendor can be bracketed too ("[AMD/ATI]"); the model comes last.
        let name = description
            .rsplit_once('[')
            .and_then(|(_, rest)| rest.split_once(']'))
            .map_or(description, |(inner, _)| inner);

        let driver = lines
            .take_while(|l| l.starts_with(char::is_whitespace))
            .find_map(|l| l.trim().strip_prefix("Kernel driver in use:"))
            .map_or("Unknown", str::trim);

        Some((name.to_string(), driver.to_string()))
    }

    #[cfg(test)]
    mod tests {
        use super::*;

        const IDS: &str = "# comment\n\
            1001  Other\n\t7590  Wrong vendor\n\
            1002  AMD\n\t7550  Navi 48\n\t\t7590 0001  Subsystem\n\
            \t7590  Navi 44 [Radeon RX 9060 XT]\n\
            10de  NVIDIA\n\t2000  Something\n";

        #[test]
        fn pci_lookup_stays_inside_the_vendor() {
            let name = lookup(IDS, "1002", "7590").unwrap();
            assert_eq!(bracketed(name), "Radeon RX 9060 XT");
            assert_eq!(lookup(IDS, "1002", "2000"), None);
            assert_eq!(lookup(IDS, "ffff", "7590"), None);
        }

        #[test]
        fn amd_revisions_pick_the_model() {
            let ids = "# device_id,\trevision_id,\tproduct_name\n\n1.0.0\n\
                7590,\tC0,\tAMD Radeon RX 9060 XT\n7590,\tC7,\tAMD Radeon RX 9060\n\
                15D8,\t0,\tZero\n";
            assert_eq!(lookup_amd(ids, "7590", 0xc0), Some("AMD Radeon RX 9060 XT"));
            assert_eq!(lookup_amd(ids, "7590", 0xc7), Some("AMD Radeon RX 9060"));
            assert_eq!(lookup_amd(ids, "15d8", 0), Some("Zero"));
            assert_eq!(lookup_amd(ids, "7590", 0xff), None);
        }

        #[test]
        fn lspci_takes_the_model_not_the_vendor() {
            let text = "00:00.0 Host bridge: AMD Thing\n\tKernel driver in use: nope\n\
                2d:00.0 VGA compatible controller: Advanced Micro Devices, Inc. [AMD/ATI] Navi 44 [Radeon RX 9060 XT] (rev c0)\n\
                \tSubsystem: X\n\tKernel driver in use: amdgpu\n";
            assert_eq!(
                parse_lspci(text),
                Some(("Radeon RX 9060 XT".into(), "amdgpu".into()))
            );
            assert_eq!(parse_lspci(""), None);
        }
    }
}
