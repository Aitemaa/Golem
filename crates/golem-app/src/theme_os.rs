//! Automatic OS light/dark theme detection (zero slow D-Bus portal calls on Linux).

use golem_core::ThemeMode;

pub fn detect_system_theme() -> ThemeMode {
    if let Ok(val) = std::env::var("GOLEM_THEME") {
        let lower = val.trim().to_ascii_lowercase();
        if lower == "light" {
            return ThemeMode::Light;
        }
        if lower == "dark" {
            return ThemeMode::Dark;
        }
    }

    #[cfg(target_os = "windows")]
    {
        detect_windows_theme()
    }
    #[cfg(target_os = "linux")]
    {
        detect_linux_theme()
    }
    #[cfg(not(any(target_os = "linux", target_os = "windows")))]
    {
        ThemeMode::Dark
    }
}

#[cfg(target_os = "linux")]
fn detect_linux_theme() -> ThemeMode {
    let settings_path = std::env::var_os("XDG_CONFIG_HOME")
        .filter(|s| !s.is_empty())
        .map(std::path::PathBuf::from)
        .or_else(|| std::env::var_os("HOME").map(|h| std::path::PathBuf::from(h).join(".config")))
        .map(|base| base.join("gtk-3.0").join("settings.ini"));

    if let Some(path) = settings_path
        && let Ok(content) = std::fs::read_to_string(path)
    {
        for line in content.lines() {
            let trimmed = line.trim();
            if let Some((k, v)) = trimmed.split_once('=') {
                let key = k.trim();
                let val = v.trim().to_ascii_lowercase();
                if key == "gtk-application-prefer-dark-theme" {
                    if val == "1" || val == "true" {
                        return ThemeMode::Dark;
                    }
                    if val == "0" || val == "false" {
                        return ThemeMode::Light;
                    }
                }
                if key == "gtk-theme-name" {
                    if val.ends_with("-dark") || val.ends_with(":dark") || val.contains("dark") {
                        return ThemeMode::Dark;
                    }
                    if val.ends_with("-light") || val.contains("light") {
                        return ThemeMode::Light;
                    }
                }
            }
        }
    }

    if let Ok(gtk) = std::env::var("GTK_THEME") {
        let lower = gtk.to_ascii_lowercase();
        if lower.contains(":dark") || lower.contains("-dark") {
            return ThemeMode::Dark;
        }
        if lower.contains(":light") || lower.contains("-light") {
            return ThemeMode::Light;
        }
    }

    ThemeMode::Dark
}

#[cfg(target_os = "windows")]
fn detect_windows_theme() -> ThemeMode {
    use windows::Win32::System::Registry::{HKEY_CURRENT_USER, RRF_RT_REG_DWORD, RegGetValueW};
    use windows::core::w;

    let mut value: u32 = 0;
    let mut size: u32 = std::mem::size_of::<u32>() as u32;
    // SAFETY: Reading a 4-byte `REG_DWORD` from `HKCU\...\Personalize\AppsUseLightTheme`.
    let status = unsafe {
        RegGetValueW(
            HKEY_CURRENT_USER,
            w!(r"Software\Microsoft\Windows\CurrentVersion\Themes\Personalize"),
            w!("AppsUseLightTheme"),
            RRF_RT_REG_DWORD,
            None,
            Some((&mut value as *mut u32).cast()),
            Some(&mut size),
        )
    };
    if status.is_ok() && value == 1 {
        ThemeMode::Light
    } else {
        ThemeMode::Dark
    }
}
