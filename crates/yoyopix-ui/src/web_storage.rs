//! localStorage helpers for palette presets and default palette.
//!
//! On WASM, uses the browser's Web Storage API.
//! On non-WASM, all functions are no-ops.

#[cfg(target_arch = "wasm32")]
fn get_storage() -> Option<web_sys::Storage> {
    web_sys::window()?.local_storage().ok()?
}

// ---------- User presets ----------

/// Save a user preset (GPL bytes) to localStorage.
#[cfg(target_arch = "wasm32")]
pub fn save_user_preset(name: &str, gpl_bytes: &[u8]) {
    if let Some(storage) = get_storage() {
        let key = format!("yosprite_preset_{}", name);
        let val = base64_encode(gpl_bytes);
        let _ = storage.set_item(&key, &val);
    }
}

#[cfg(not(target_arch = "wasm32"))]
pub fn save_user_preset(_name: &str, _gpl_bytes: &[u8]) {}

/// Load all user presets from localStorage.
/// Returns vec of (name, gpl_bytes).
#[cfg(target_arch = "wasm32")]
pub fn load_user_presets() -> Vec<(String, Vec<u8>)> {
    let mut result = Vec::new();
    if let Some(storage) = get_storage() {
        let len = storage.length().unwrap_or(0);
        for i in 0..len {
            if let Ok(Some(key)) = storage.key(i) {
                if let Some(name) = key.strip_prefix("yosprite_preset_") {
                    if let Ok(Some(val)) = storage.get_item(&key) {
                        if let Some(bytes) = base64_decode(&val) {
                            result.push((name.to_string(), bytes));
                        }
                    }
                }
            }
        }
    }
    result
}

#[cfg(not(target_arch = "wasm32"))]
pub fn load_user_presets() -> Vec<(String, Vec<u8>)> { Vec::new() }

/// Delete a user preset from localStorage.
#[cfg(target_arch = "wasm32")]
pub fn delete_user_preset(name: &str) {
    if let Some(storage) = get_storage() {
        let key = format!("yosprite_preset_{}", name);
        let _ = storage.remove_item(&key);
    }
}

#[cfg(not(target_arch = "wasm32"))]
pub fn delete_user_preset(_name: &str) {}

// ---------- Pinned list ----------

/// Save the list of pinned preset names (JSON array).
#[cfg(target_arch = "wasm32")]
pub fn save_pinned_list(names: &[String]) {
    if let Some(storage) = get_storage() {
        // Simple JSON: ["name1","name2",...]
        let json = format!("[{}]", names.iter()
            .map(|n| format!("\"{}\"", n.replace('\\', "\\\\").replace('"', "\\\"")))
            .collect::<Vec<_>>()
            .join(","));
        let _ = storage.set_item("yosprite_pinned", &json);
    }
}

#[cfg(not(target_arch = "wasm32"))]
pub fn save_pinned_list(_names: &[String]) {}

/// Load pinned preset names.
#[cfg(target_arch = "wasm32")]
pub fn load_pinned_list() -> Vec<String> {
    if let Some(storage) = get_storage() {
        if let Ok(Some(val)) = storage.get_item("yosprite_pinned") {
            // Minimal JSON array parse
            return parse_json_string_array(&val);
        }
    }
    Vec::new()
}

#[cfg(not(target_arch = "wasm32"))]
pub fn load_pinned_list() -> Vec<String> { Vec::new() }

// ---------- Default palette ----------

/// Save a default palette to localStorage.
#[cfg(target_arch = "wasm32")]
pub fn save_default_palette(gpl_bytes: &[u8]) {
    if let Some(storage) = get_storage() {
        let val = base64_encode(gpl_bytes);
        let _ = storage.set_item("yosprite_default_palette", &val);
    }
}

#[cfg(not(target_arch = "wasm32"))]
pub fn save_default_palette(_gpl_bytes: &[u8]) {}

/// Load default palette from localStorage.
#[cfg(target_arch = "wasm32")]
pub fn load_default_palette() -> Option<Vec<u8>> {
    let storage = get_storage()?;
    let val = storage.get_item("yosprite_default_palette").ok()??;
    base64_decode(&val)
}

#[cfg(not(target_arch = "wasm32"))]
pub fn load_default_palette() -> Option<Vec<u8>> { None }

// ---------- Pinned fonts ----------

/// Save the list of pinned font names (JSON array).
#[cfg(target_arch = "wasm32")]
pub fn save_pinned_font_list(names: &[String]) {
    if let Some(storage) = get_storage() {
        let json = format!("[{}]", names.iter()
            .map(|n| format!("\"{}\"", n.replace('\\', "\\\\").replace('"', "\\\"")))
            .collect::<Vec<_>>()
            .join(","));
        let _ = storage.set_item("yosprite_pinned_fonts", &json);
    }
}

#[cfg(not(target_arch = "wasm32"))]
pub fn save_pinned_font_list(_names: &[String]) {}

/// Load pinned font names.
#[cfg(target_arch = "wasm32")]
pub fn load_pinned_font_list() -> Vec<String> {
    if let Some(storage) = get_storage() {
        if let Ok(Some(val)) = storage.get_item("yosprite_pinned_fonts") {
            return parse_json_string_array(&val);
        }
    }
    Vec::new()
}

#[cfg(not(target_arch = "wasm32"))]
pub fn load_pinned_font_list() -> Vec<String> { Vec::new() }

// ---------- Theme preference ----------

/// Save theme mode ("dark" or "light") to localStorage.
#[cfg(target_arch = "wasm32")]
pub fn save_theme(dark_mode: bool) {
    if let Some(storage) = get_storage() {
        let val = if dark_mode { "dark" } else { "light" };
        let _ = storage.set_item("yosprite_theme", val);
    }
}

#[cfg(not(target_arch = "wasm32"))]
pub fn save_theme(_dark_mode: bool) {}

/// Load theme mode from localStorage. Returns Some(true) for dark, Some(false) for light.
#[cfg(target_arch = "wasm32")]
pub fn load_theme() -> Option<bool> {
    let storage = get_storage()?;
    let val = storage.get_item("yosprite_theme").ok()??;
    match val.as_str() {
        "dark" => Some(true),
        "light" => Some(false),
        _ => None,
    }
}

#[cfg(not(target_arch = "wasm32"))]
pub fn load_theme() -> Option<bool> { None }

// ---------- Preferences ----------

/// Save preferences (pipe-delimited string) to localStorage.
#[cfg(target_arch = "wasm32")]
pub fn save_preferences(data: &str) {
    if let Some(storage) = get_storage() {
        let _ = storage.set_item("yosprite_preferences", data);
    }
}

#[cfg(not(target_arch = "wasm32"))]
pub fn save_preferences(_data: &str) {}

/// Load preferences from localStorage.
#[cfg(target_arch = "wasm32")]
pub fn load_preferences() -> Option<String> {
    let storage = get_storage()?;
    storage.get_item("yosprite_preferences").ok()?
}

#[cfg(not(target_arch = "wasm32"))]
pub fn load_preferences() -> Option<String> { None }

// ---------- Style (egui theme JSON) ----------

/// Save the full egui Style as JSON to localStorage.
#[cfg(target_arch = "wasm32")]
pub fn save_style(json: &str) {
    if let Some(storage) = get_storage() {
        let _ = storage.set_item("yosprite_style", json);
    }
}

#[cfg(not(target_arch = "wasm32"))]
pub fn save_style(_json: &str) {}

/// Load the egui Style JSON from localStorage.
#[cfg(target_arch = "wasm32")]
pub fn load_style() -> Option<String> {
    let storage = get_storage()?;
    storage.get_item("yosprite_style").ok()?
}

#[cfg(not(target_arch = "wasm32"))]
pub fn load_style() -> Option<String> { None }

// ---------- Pixels per point ----------

/// Save UI scale (pixels per point) to localStorage.
#[cfg(target_arch = "wasm32")]
pub fn save_pixels_per_point(ppp: f32) {
    if let Some(storage) = get_storage() {
        let _ = storage.set_item("yosprite_ppp", &format!("{:.2}", ppp));
    }
}

#[cfg(not(target_arch = "wasm32"))]
pub fn save_pixels_per_point(_ppp: f32) {}

/// Load UI scale from localStorage.
#[cfg(target_arch = "wasm32")]
pub fn load_pixels_per_point() -> Option<f32> {
    let storage = get_storage()?;
    let val = storage.get_item("yosprite_ppp").ok()??;
    val.parse().ok()
}

#[cfg(not(target_arch = "wasm32"))]
pub fn load_pixels_per_point() -> Option<f32> { None }

// ---------- Godot plugin ----------

#[cfg(target_arch = "wasm32")]
pub fn save_godot_plugin_enabled(enabled: bool) {
    if let Some(storage) = get_storage() {
        let _ = storage.set_item("yosprite_godot_plugin", if enabled { "1" } else { "0" });
    }
}

#[cfg(not(target_arch = "wasm32"))]
pub fn save_godot_plugin_enabled(_enabled: bool) {}

#[cfg(target_arch = "wasm32")]
pub fn load_godot_plugin_enabled() -> bool {
    get_storage()
        .and_then(|s| s.get_item("yosprite_godot_plugin").ok()?)
        .map_or(false, |v| v == "1")
}

#[cfg(not(target_arch = "wasm32"))]
pub fn load_godot_plugin_enabled() -> bool { false }

// ---------- Session ----------

/// Save auth session to localStorage.
/// Format: "jwt|email|tier|expires_at|auth_provider"
#[cfg(target_arch = "wasm32")]
pub fn save_session(jwt: &str, email: &str, tier: &str, expires_at: u64, auth_provider: &str) {
    if let Some(storage) = get_storage() {
        let val = format!("{}|{}|{}|{}|{}", jwt, email, tier, expires_at, auth_provider);
        let _ = storage.set_item("yosprite_session", &val);
    }
}

#[cfg(not(target_arch = "wasm32"))]
pub fn save_session(_jwt: &str, _email: &str, _tier: &str, _expires_at: u64, _auth_provider: &str) {}

/// Load auth session from localStorage.
/// Returns (jwt, email, tier, expires_at, auth_provider).
/// Backwards-compatible: old sessions without auth_provider default to "email".
#[cfg(target_arch = "wasm32")]
pub fn load_session() -> Option<(String, String, String, u64, String)> {
    let storage = get_storage()?;
    let val = storage.get_item("yosprite_session").ok()??;
    let parts: Vec<&str> = val.splitn(5, '|').collect();
    if parts.len() >= 4 {
        let expires_at = parts[3].parse::<u64>().unwrap_or(0);
        let auth_provider = if parts.len() >= 5 { parts[4].to_string() } else { "email".to_string() };
        Some((
            parts[0].to_string(),
            parts[1].to_string(),
            parts[2].to_string(),
            expires_at,
            auth_provider,
        ))
    } else {
        None
    }
}

#[cfg(not(target_arch = "wasm32"))]
pub fn load_session() -> Option<(String, String, String, u64, String)> { None }

/// Clear auth session from localStorage.
#[cfg(target_arch = "wasm32")]
pub fn clear_session() {
    if let Some(storage) = get_storage() {
        let _ = storage.remove_item("yosprite_session");
    }
}

#[cfg(not(target_arch = "wasm32"))]
pub fn clear_session() {}

// ---------- Export counter ----------

/// Save daily export counter. Format: "YYYY-MM-DD|count"
#[cfg(target_arch = "wasm32")]
pub fn save_export_counter(date: &str, count: u32) {
    if let Some(storage) = get_storage() {
        let val = format!("{}|{}", date, count);
        let _ = storage.set_item("yosprite_exports", &val);
    }
}

#[cfg(not(target_arch = "wasm32"))]
pub fn save_export_counter(_date: &str, _count: u32) {}

/// Load daily export counter. Returns (date, count).
#[cfg(target_arch = "wasm32")]
pub fn load_export_counter() -> Option<(String, u32)> {
    let storage = get_storage()?;
    let val = storage.get_item("yosprite_exports").ok()??;
    let parts: Vec<&str> = val.splitn(2, '|').collect();
    if parts.len() == 2 {
        let count = parts[1].parse::<u32>().unwrap_or(0);
        Some((parts[0].to_string(), count))
    } else {
        None
    }
}

#[cfg(not(target_arch = "wasm32"))]
pub fn load_export_counter() -> Option<(String, u32)> { None }

// ---------- News cache ----------

/// Save news JSON to localStorage.
#[cfg(target_arch = "wasm32")]
pub fn save_news_cache(json: &str) {
    if let Some(storage) = get_storage() {
        let _ = storage.set_item("yosprite_news", json);
    }
}

#[cfg(not(target_arch = "wasm32"))]
pub fn save_news_cache(_json: &str) {}

/// Load cached news JSON from localStorage.
#[cfg(target_arch = "wasm32")]
pub fn load_news_cache() -> Option<String> {
    let storage = get_storage()?;
    storage.get_item("yosprite_news").ok()?
}

#[cfg(not(target_arch = "wasm32"))]
pub fn load_news_cache() -> Option<String> { None }

// ---------- Helpers ----------

/// Simple base64 encode (no external dep needed, URL-safe not required).
#[cfg(target_arch = "wasm32")]
fn base64_encode(data: &[u8]) -> String {
    const CHARS: &[u8] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";
    let mut result = String::with_capacity((data.len() + 2) / 3 * 4);
    for chunk in data.chunks(3) {
        let b0 = chunk[0] as u32;
        let b1 = if chunk.len() > 1 { chunk[1] as u32 } else { 0 };
        let b2 = if chunk.len() > 2 { chunk[2] as u32 } else { 0 };
        let triple = (b0 << 16) | (b1 << 8) | b2;
        result.push(CHARS[((triple >> 18) & 0x3F) as usize] as char);
        result.push(CHARS[((triple >> 12) & 0x3F) as usize] as char);
        if chunk.len() > 1 {
            result.push(CHARS[((triple >> 6) & 0x3F) as usize] as char);
        } else {
            result.push('=');
        }
        if chunk.len() > 2 {
            result.push(CHARS[(triple & 0x3F) as usize] as char);
        } else {
            result.push('=');
        }
    }
    result
}

/// Simple base64 decode.
#[cfg(target_arch = "wasm32")]
fn base64_decode(input: &str) -> Option<Vec<u8>> {
    fn char_val(c: u8) -> Option<u8> {
        match c {
            b'A'..=b'Z' => Some(c - b'A'),
            b'a'..=b'z' => Some(c - b'a' + 26),
            b'0'..=b'9' => Some(c - b'0' + 52),
            b'+' => Some(62),
            b'/' => Some(63),
            _ => None,
        }
    }

    let bytes: Vec<u8> = input.bytes().filter(|b| *b != b'\n' && *b != b'\r' && *b != b' ').collect();
    if bytes.len() % 4 != 0 {
        return None;
    }

    let mut result = Vec::with_capacity(bytes.len() / 4 * 3);
    for chunk in bytes.chunks(4) {
        let a = char_val(chunk[0])?;
        let b = char_val(chunk[1])?;
        result.push((a << 2) | (b >> 4));
        if chunk[2] != b'=' {
            let c = char_val(chunk[2])?;
            result.push((b << 4) | (c >> 2));
            if chunk[3] != b'=' {
                let d = char_val(chunk[3])?;
                result.push((c << 6) | d);
            }
        }
    }
    Some(result)
}

// ---------- Mood boards ----------

/// Save mood boards JSON to localStorage.
#[cfg(target_arch = "wasm32")]
pub fn save_mood_boards(json: &str) {
    if let Some(storage) = get_storage() {
        let _ = storage.set_item("yosprite_mood_boards", json);
    }
}

#[cfg(not(target_arch = "wasm32"))]
pub fn save_mood_boards(_json: &str) {}

/// Load mood boards JSON from localStorage.
#[cfg(target_arch = "wasm32")]
pub fn load_mood_boards() -> Option<String> {
    let storage = get_storage()?;
    storage.get_item("yosprite_mood_boards").ok()?
}

#[cfg(not(target_arch = "wasm32"))]
pub fn load_mood_boards() -> Option<String> { None }

/// Save mood board workspace tabs to localStorage (list of board IDs in order).
#[cfg(target_arch = "wasm32")]
pub fn save_mood_board_tabs(json: &str) {
    if let Some(storage) = get_storage() {
        let _ = storage.set_item("yosprite_mood_board_tabs", json);
    }
}

#[cfg(not(target_arch = "wasm32"))]
pub fn save_mood_board_tabs(_json: &str) {}

/// Load mood board workspace tabs from localStorage.
#[cfg(target_arch = "wasm32")]
pub fn load_mood_board_tabs() -> Option<String> {
    let storage = get_storage()?;
    storage.get_item("yosprite_mood_board_tabs").ok()?
}

#[cfg(not(target_arch = "wasm32"))]
pub fn load_mood_board_tabs() -> Option<String> { None }

/// Clear all mood board data from localStorage.
#[cfg(target_arch = "wasm32")]
pub fn clear_mood_boards() {
    if let Some(storage) = get_storage() {
        let _ = storage.remove_item("yosprite_mood_boards");
        let _ = storage.remove_item("yosprite_mood_board_tabs");
    }
}

#[cfg(not(target_arch = "wasm32"))]
pub fn clear_mood_boards() {}

/// Minimal JSON string array parser: ["foo","bar"] -> vec!["foo","bar"]
#[cfg(target_arch = "wasm32")]
fn parse_json_string_array(json: &str) -> Vec<String> {
    let trimmed = json.trim();
    if !trimmed.starts_with('[') || !trimmed.ends_with(']') {
        return Vec::new();
    }
    let inner = &trimmed[1..trimmed.len()-1];
    let mut result = Vec::new();
    let mut chars = inner.chars().peekable();
    while let Some(&c) = chars.peek() {
        if c == '"' {
            chars.next(); // consume opening "
            let mut s = String::new();
            loop {
                match chars.next() {
                    Some('\\') => {
                        if let Some(escaped) = chars.next() {
                            s.push(escaped);
                        }
                    }
                    Some('"') => break,
                    Some(c) => s.push(c),
                    None => break,
                }
            }
            result.push(s);
        } else {
            chars.next();
        }
    }
    result
}

// ---------- Shader presets ----------

/// Save a shader preset (JSON string) to localStorage.
#[cfg(target_arch = "wasm32")]
pub fn save_shader_preset(name: &str, json: &str) {
    if let Some(storage) = get_storage() {
        let key = format!("yosprite_shader_{}", name);
        let _ = storage.set_item(&key, json);
    }
}

#[cfg(not(target_arch = "wasm32"))]
pub fn save_shader_preset(_name: &str, _json: &str) {}

/// Load all shader presets from localStorage.
/// Returns deserialized ShaderPreset structs.
#[cfg(target_arch = "wasm32")]
pub fn load_shader_presets() -> Vec<crate::panels::shader_editor::ShaderPreset> {
    let mut result = Vec::new();
    if let Some(storage) = get_storage() {
        let len = storage.length().unwrap_or(0);
        for i in 0..len {
            if let Ok(Some(key)) = storage.key(i) {
                if key.starts_with("yosprite_shader_") {
                    if let Ok(Some(val)) = storage.get_item(&key) {
                        if let Some(preset) = crate::panels::shader_editor::preset_from_json(&val) {
                            result.push(preset);
                        }
                    }
                }
            }
        }
    }
    result
}

#[cfg(not(target_arch = "wasm32"))]
pub fn load_shader_presets() -> Vec<crate::panels::shader_editor::ShaderPreset> { Vec::new() }

/// Delete a shader preset from localStorage.
#[cfg(target_arch = "wasm32")]
pub fn delete_shader_preset(name: &str) {
    if let Some(storage) = get_storage() {
        let key = format!("yosprite_shader_{}", name);
        let _ = storage.remove_item(&key);
    }
}

#[cfg(not(target_arch = "wasm32"))]
pub fn delete_shader_preset(_name: &str) {}
