/// PWA helpers — detect standalone mode, trigger install prompt, close window.
/// Only compiled for WASM targets.

/// Returns true if running as an installed PWA (standalone display mode).
pub fn is_pwa() -> bool {
    js_sys::eval("window.yospriteIsPwa === true")
        .map(|v| v.as_bool().unwrap_or(false))
        .unwrap_or(false)
}

/// Returns true if the browser has a deferred install prompt available.
pub fn has_install_prompt() -> bool {
    js_sys::eval("window.yospriteInstallPrompt !== null")
        .map(|v| v.as_bool().unwrap_or(false))
        .unwrap_or(false)
}

/// Trigger the PWA install prompt (shows the browser's native install dialog).
pub fn trigger_install() {
    let _ = js_sys::eval(
        "if (window.yospriteInstallPrompt) { \
            window.yospriteInstallPrompt.prompt(); \
            window.yospriteInstallPrompt = null; \
        }"
    );
}

/// Close the PWA window. Only works in standalone mode.
pub fn close_window() {
    let _ = js_sys::eval("window.close()");
}

/// Returns true if an update was detected by the service worker.
pub fn has_update_available() -> bool {
    js_sys::eval("localStorage.getItem('yosprite_update_available') === 'true'")
        .map(|v| v.as_bool().unwrap_or(false))
        .unwrap_or(false)
}

/// Clear the update-available flag without reloading.
pub fn clear_update_flag() {
    let _ = js_sys::eval("localStorage.removeItem('yosprite_update_available')");
}

/// Clear the update-available flag and reload to apply the update.
pub fn apply_update() {
    let _ = js_sys::eval(
        "localStorage.removeItem('yosprite_update_available'); \
         location.reload();"
    );
}
