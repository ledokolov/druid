//! Браузер по умолчанию: проверить и предложить.
//!
//! macOS — LaunchServices (система сама спросит подтверждение). Работает, только когда
//! Druid запущен как Druid.app: ссылки открываются по идентификатору приложения.
//! Windows — открываем системный экран «Приложения по умолчанию»: выбрать браузер
//! программно Windows не разрешает. Linux — `xdg-settings` с druid.desktop.

use serde::Serialize;

#[derive(Debug, Clone, Serialize, PartialEq)]
pub struct Status {
    /// `None` — не удалось узнать.
    pub is_default: Option<bool>,
    /// Можно ли нажать «Сделать по умолчанию».
    pub can_set: bool,
    /// Пояснение, если нельзя.
    pub hint: String,
}

#[cfg(target_os = "macos")]
pub const BUNDLE_ID: &str = "app.druid.browser";

#[cfg(target_os = "macos")]
mod mac {
    use std::ffi::{CStr, c_char, c_void};

    type CFStringRef = *const c_void;
    const UTF8: u32 = 0x0800_0100;

    #[link(name = "CoreFoundation", kind = "framework")]
    unsafe extern "C" {
        fn CFStringCreateWithCString(alloc: *const c_void, s: *const c_char, encoding: u32) -> CFStringRef;
        fn CFStringGetCString(s: CFStringRef, buf: *mut c_char, size: isize, encoding: u32) -> bool;
        fn CFRelease(cf: *const c_void);
    }

    #[link(name = "CoreServices", kind = "framework")]
    unsafe extern "C" {
        fn LSCopyDefaultHandlerForURLScheme(scheme: CFStringRef) -> CFStringRef;
        fn LSSetDefaultHandlerForURLScheme(scheme: CFStringRef, bundle: CFStringRef) -> i32;
    }

    struct CfString(CFStringRef);
    impl CfString {
        fn new(s: &str) -> Self {
            let c = std::ffi::CString::new(s).unwrap();
            Self(unsafe { CFStringCreateWithCString(std::ptr::null(), c.as_ptr(), UTF8) })
        }
    }
    impl Drop for CfString {
        fn drop(&mut self) {
            if !self.0.is_null() {
                unsafe { CFRelease(self.0) };
            }
        }
    }

    pub fn handler(scheme: &str) -> Option<String> {
        let scheme = CfString::new(scheme);
        let result = CfString(unsafe { LSCopyDefaultHandlerForURLScheme(scheme.0) });
        if result.0.is_null() {
            return None;
        }
        let mut buf = [0 as c_char; 512];
        let ok = unsafe { CFStringGetCString(result.0, buf.as_mut_ptr(), buf.len() as isize, UTF8) };
        ok.then(|| unsafe { CStr::from_ptr(buf.as_ptr()) }.to_string_lossy().into_owned())
    }

    pub fn set_handler(scheme: &str, bundle: &str) -> i32 {
        let scheme = CfString::new(scheme);
        let bundle = CfString::new(bundle);
        unsafe { LSSetDefaultHandlerForURLScheme(scheme.0, bundle.0) }
    }
}

/// Запущены ли мы из Druid.app (а не голым файлом из target/).
#[cfg(target_os = "macos")]
fn in_app_bundle() -> bool {
    std::env::current_exe().map(|p| p.to_string_lossy().contains(".app/Contents/MacOS/")).unwrap_or(false)
}

pub fn status() -> Status {
    #[cfg(target_os = "macos")]
    {
        let is_default = mac::handler("http").map(|h| h.eq_ignore_ascii_case(BUNDLE_ID));
        if !in_app_bundle() {
            return Status { is_default, can_set: false, hint: "Установите Druid.app в «Программы» — тогда его можно сделать браузером по умолчанию.".into() };
        }
        Status { is_default, can_set: is_default != Some(true), hint: String::new() }
    }
    #[cfg(target_os = "linux")]
    {
        let current = std::process::Command::new("xdg-settings").args(["get", "default-web-browser"]).output().ok();
        let is_default = current.filter(|o| o.status.success()).map(|o| String::from_utf8_lossy(&o.stdout).trim() == "druid.desktop");
        Status { is_default, can_set: is_default != Some(true), hint: String::new() }
    }
    #[cfg(target_os = "windows")]
    {
        Status { is_default: None, can_set: true, hint: "Откроются настройки Windows — выберите там Druid в разделе «Веб-браузер».".into() }
    }
}

pub fn make_default() -> Result<(), String> {
    #[cfg(target_os = "macos")]
    {
        if !in_app_bundle() {
            return Err("сначала установите Druid.app".into());
        }
        // macOS покажет своё окно «Использовать Druid?» — ответ за пользователем.
        for scheme in ["http", "https"] {
            let code = mac::set_handler(scheme, BUNDLE_ID);
            if code != 0 {
                return Err(format!("macOS отказала (код {code})"));
            }
        }
        Ok(())
    }
    #[cfg(target_os = "linux")]
    {
        let ok = std::process::Command::new("xdg-settings")
            .args(["set", "default-web-browser", "druid.desktop"])
            .status()
            .map(|s| s.success())
            .unwrap_or(false);
        if ok { Ok(()) } else { Err("xdg-settings не смог — установите Druid пакетом .deb или скриптом install.sh из архива".into()) }
    }
    #[cfg(target_os = "windows")]
    {
        std::process::Command::new("cmd")
            .args(["/C", "start", "", "ms-settings:defaultapps"])
            .spawn()
            .map(|_| ())
            .map_err(|e| format!("не удалось открыть настройки Windows ({e})"))
    }
}
