/// Laptop panels are wired over eDP, LVDS or DSI; anything else has a cable.
fn describe(connector: &str, width: i64, height: i64, hz: f64) -> String {
    let kind = if ["eDP", "LVDS", "DSI"]
        .iter()
        .any(|p| connector.starts_with(p))
    {
        "Built-in"
    } else {
        "External"
    };
    format!("{width}x{height} @ {}Hz [{kind}]", hz.round())
}

fn parse_size(s: &str) -> Option<(i64, i64)> {
    let (w, h) = s.split_once('x')?;
    Some((w.parse().ok()?, h.parse().ok()?))
}

/// Outputs start at column zero, with their modes indented beneath:
/// `    2560x1440 px, 180.000000 Hz (preferred, current)`
fn parse_wlr_randr(text: &str) -> Vec<String> {
    let mut connector = "";
    let mut displays = Vec::new();

    for line in text.lines() {
        if !line.starts_with(char::is_whitespace) {
            connector = line.split_whitespace().next().unwrap_or("");
        } else if line.contains("current")
            && let Some((size, rest)) = line.trim().split_once(" px, ")
            && let Some((w, h)) = parse_size(size)
            && let Some(hz) = rest.split(" Hz").next().and_then(|s| s.parse().ok())
        {
            displays.push(describe(connector, w, h, hz));
        }
    }

    displays
}

/// Same shape as wlr-randr, but the active rate is starred in a row of them:
/// `   1920x1080     60.01*+  59.97`
fn parse_xrandr(text: &str) -> Vec<String> {
    let mut connector = "";
    let mut displays = Vec::new();

    for line in text.lines() {
        let mut words = line.split_whitespace();
        let first = words.next().unwrap_or("");

        if !line.starts_with(char::is_whitespace) {
            connector = first;
        } else if let Some((w, h)) = parse_size(first)
            && let Some(hz) = words
                .find_map(|s| s.split_once('*'))
                .and_then(|(rate, _)| rate.parse().ok())
        {
            displays.push(describe(connector, w, h, hz));
        }
    }

    displays
}

pub fn detect_displays() -> Vec<String> {
    let mut displays = Vec::new();

    if std::env::var("WAYLAND_DISPLAY").is_ok() {
        if let Ok(output) = std::process::Command::new("hyprctl")
            .args(["monitors", "-j"])
            .output()
            && let Ok(json) = serde_json::from_slice::<serde_json::Value>(&output.stdout)
            && let Some(monitors) = json.as_array()
        {
            for mon in monitors {
                let width = mon["width"].as_i64().unwrap_or(0);
                let height = mon["height"].as_i64().unwrap_or(0);
                let hz = mon["refreshRate"].as_f64().unwrap_or(0.0);
                let connector = mon["name"].as_str().unwrap_or("");
                displays.push(describe(connector, width, height, hz));
            }
        }

        if displays.is_empty()
            && let Ok(output) = std::process::Command::new("swaymsg")
                .args(["-t", "get_outputs", "-r"])
                .output()
            && let Ok(json) = serde_json::from_slice::<serde_json::Value>(&output.stdout)
            && let Some(outputs) = json.as_array()
        {
            for output in outputs {
                if let Some(current_mode) = output["current_mode"].as_object() {
                    let width = current_mode["width"].as_i64().unwrap_or(0);
                    let height = current_mode["height"].as_i64().unwrap_or(0);
                    let hz = current_mode["refresh"].as_i64().unwrap_or(0) as f64 / 1000.0;
                    let connector = output["name"].as_str().unwrap_or("");
                    displays.push(describe(connector, width, height, hz));
                }
            }
        }

        if displays.is_empty()
            && let Ok(output) = std::process::Command::new("wlr-randr").output()
            && let Ok(text) = String::from_utf8(output.stdout)
        {
            displays = parse_wlr_randr(&text);
        }
    }

    if displays.is_empty()
        && std::env::var("DISPLAY").is_ok()
        && let Ok(output) = std::process::Command::new("xrandr").output()
        && let Ok(text) = String::from_utf8(output.stdout)
    {
        displays = parse_xrandr(&text);
    }

    #[cfg(target_os = "macos")]
    {
        if displays.is_empty()
            && let Ok(output) = std::process::Command::new("system_profiler")
                .arg("SPDisplaysDataType")
                .output()
            && let Ok(text) = String::from_utf8(output.stdout)
        {
            for line in text.lines() {
                if line.contains("Resolution:") {
                    if let Some(res) = line.split(':').nth(1) {
                        displays.push(res.trim().to_string());
                    }
                }
            }
        }
    }

    #[cfg(target_os = "windows")]
    {
        use std::mem;
        use windows_sys::Win32::Graphics::Gdi::{
            DEVMODEW, DISPLAY_DEVICEW, ENUM_CURRENT_SETTINGS, EnumDisplayDevicesW,
            EnumDisplaySettingsW,
        };

        if displays.is_empty() {
            unsafe {
                let mut i = 0;
                let mut display_device: DISPLAY_DEVICEW = mem::zeroed();
                display_device.cb = mem::size_of::<DISPLAY_DEVICEW>() as u32;

                while EnumDisplayDevicesW(std::ptr::null(), i, &mut display_device, 0) != 0 {
                    if (display_device.StateFlags & 1) != 0 {
                        let mut dev_mode: DEVMODEW = mem::zeroed();
                        dev_mode.dmSize = mem::size_of::<DEVMODEW>() as u16;

                        if EnumDisplaySettingsW(
                            display_device.DeviceName.as_ptr(),
                            ENUM_CURRENT_SETTINGS,
                            &mut dev_mode,
                        ) != 0
                        {
                            displays.push(format!(
                                "{}x{} @ {}Hz",
                                dev_mode.dmPelsWidth,
                                dev_mode.dmPelsHeight,
                                dev_mode.dmDisplayFrequency
                            ));
                        }
                    }
                    i += 1;
                }
            }
        }
    }

    if displays.is_empty() {
        displays.push("Unknown Display".to_string());
    }

    displays
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn xrandr_reads_the_starred_mode_of_each_output() {
        let text = "\
Screen 0: minimum 320 x 200, current 4480 x 1440, maximum 16384 x 16384
eDP-1 connected primary 1920x1080+0+0 (normal left inverted right) 344mm x 194mm
   1920x1080     60.01*+  59.97
   1680x1050     59.95
HDMI-1 disconnected (normal left inverted right x axis y axis)
DP-1 connected 2560x1440+1920+0 (normal left inverted right) 600mm x 340mm
   2560x1440     59.95 +  179.88*
";
        assert_eq!(
            parse_xrandr(text),
            [
                "1920x1080 @ 60Hz [Built-in]",
                "2560x1440 @ 180Hz [External]"
            ]
        );
    }

    #[test]
    fn wlr_randr_reads_the_current_mode() {
        let text = "\
DP-1 \"ASUSTek COMPUTER INC XG27ACS (DP-1)\"
  Enabled: yes
  Modes:
    2560x1440 px, 59.951000 Hz (preferred)
    2560x1440 px, 180.000000 Hz (current)
eDP-1 \"Panel\"
  Modes:
    1920x1200 px, 59.999001 Hz (preferred, current)
";
        assert_eq!(
            parse_wlr_randr(text),
            [
                "2560x1440 @ 180Hz [External]",
                "1920x1200 @ 60Hz [Built-in]"
            ]
        );
    }
}
