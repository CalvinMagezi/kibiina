//! Small questions for the computer, asked without unsafe code.

/// The language the person's computer speaks, such as `en_UG`.
#[cfg(windows)]
pub fn locale() -> Option<String> {
    windows_registry::CURRENT_USER
        .open(r"Control Panel\International")
        .and_then(|k| k.get_string("LocaleName"))
        .ok()
}

#[cfg(target_os = "macos")]
pub fn locale() -> Option<String> {
    let out = std::process::Command::new("/usr/bin/defaults")
        .args(["read", "-g", "AppleLocale"])
        .output()
        .ok()?;
    String::from_utf8(out.stdout)
        .ok()
        .map(|s| s.trim().to_string())
}

#[cfg(not(any(windows, target_os = "macos")))]
pub fn locale() -> Option<String> {
    std::env::var("LANG").ok()
}

/// Whether the Windows taskbar is light, so the icon on it must be dark.
/// Windows does not paint tray icons.
#[cfg(windows)]
pub fn light_taskbar() -> bool {
    windows_registry::CURRENT_USER
        .open(r"Software\Microsoft\Windows\CurrentVersion\Themes\Personalize")
        .and_then(|k| k.get_u32("SystemUsesLightTheme"))
        .is_ok_and(|v| v == 1)
}

#[cfg(not(windows))]
pub fn light_taskbar() -> bool {
    false
}
