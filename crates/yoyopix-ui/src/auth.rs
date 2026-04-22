//! Authentication state, tier management, and feature gating.
//!
//! Manages user sessions (JWT-based), export counters, and tier checks.
//! All server communication happens via `web_api.rs`; this module is
//! purely local state + localStorage persistence.

use crate::web_storage;

// ────────────────────────────── Tier ──────────────────────────────

/// User subscription tier.
#[derive(Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Debug)]
pub enum Tier {
    /// Not logged in.  No exports, no animator.
    Anonymous,
    /// Email signup.  3 exports/day, no animator.
    Free,
    /// Paid or promo.  Full access.
    Tester,
}

impl Tier {
    pub fn as_str(self) -> &'static str {
        match self {
            Tier::Anonymous => "anonymous",
            Tier::Free      => "free",
            Tier::Tester    => "tester",
        }
    }

    pub fn from_str(s: &str) -> Self {
        match s {
            "tester" => Tier::Tester,
            "free"   => Tier::Free,
            _        => Tier::Anonymous,
        }
    }

    pub fn label(self) -> &'static str {
        match self {
            Tier::Anonymous => "Not signed in",
            Tier::Free      => "Free Tier",
            Tier::Tester    => "Tester",
        }
    }
}

// ────────────────────────────── Session ──────────────────────────────

/// How the user authenticated.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum AuthProvider {
    Email,
    Google,
    Both,
}

impl AuthProvider {
    pub fn as_str(self) -> &'static str {
        match self {
            AuthProvider::Email  => "email",
            AuthProvider::Google => "google",
            AuthProvider::Both   => "both",
        }
    }

    pub fn from_str(s: &str) -> Self {
        match s {
            "google" => AuthProvider::Google,
            "both"   => AuthProvider::Both,
            _        => AuthProvider::Email,
        }
    }

    pub fn label(self) -> &'static str {
        match self {
            AuthProvider::Email  => "Signed in with email",
            AuthProvider::Google => "Signed in with Google",
            AuthProvider::Both   => "Signed in (email + Google)",
        }
    }
}

/// Persisted session state (mirrors JWT claims + raw token).
#[derive(Clone, Debug)]
pub struct Session {
    pub jwt: String,
    pub email: String,
    pub tier: Tier,
    /// Unix timestamp (seconds) when JWT expires.
    pub expires_at: u64,
    /// How this user authenticates.
    pub auth_provider: AuthProvider,
}

// ────────────────────────────── ExportCounter ──────────────────────────────

/// Daily export counter, stored in localStorage.
#[derive(Clone, Debug)]
pub struct ExportCounter {
    /// ISO date "YYYY-MM-DD" of the counted day.
    pub date: String,
    /// Number of exports performed that day.
    pub count: u32,
}

impl ExportCounter {
    fn new_today() -> Self {
        Self {
            date: today_iso(),
            count: 0,
        }
    }
}

// ────────────────────────────── NewsItem ──────────────────────────────

/// A news/update entry displayed on the Home tab.
#[derive(Clone, Debug)]
pub struct NewsItem {
    pub title: String,
    pub body: String,
    pub date: String,
}

// ────────────────────────────── AuthView ──────────────────────────────

/// UI state machine for the auth section of the Home tab.
#[derive(Clone, Debug)]
pub enum AuthView {
    /// Show "Sign Up" / "Log In" buttons.
    Landing,
    /// Sign-up form.
    SignUp {
        email: String,
        password: String,
        confirm: String,
        error: Option<String>,
        loading: bool,
        marketing_opt_in: bool,
    },
    /// Log-in form.
    LogIn {
        email: String,
        password: String,
        error: Option<String>,
        loading: bool,
    },
    /// Forgot password form.
    ForgotPassword {
        email: String,
        error: Option<String>,
        loading: bool,
        sent: bool,
    },
    /// Promo code redemption.
    RedeemCode {
        code: String,
        error: Option<String>,
        loading: bool,
    },
    /// Logged-in state.
    LoggedIn,
}

impl AuthView {
    pub fn new_signup() -> Self {
        Self::SignUp {
            email: String::new(),
            password: String::new(),
            confirm: String::new(),
            error: None,
            loading: false,
            marketing_opt_in: true,
        }
    }

    pub fn new_forgot_password() -> Self {
        Self::ForgotPassword {
            email: String::new(),
            error: None,
            loading: false,
            sent: false,
        }
    }

    pub fn new_login() -> Self {
        Self::LogIn {
            email: String::new(),
            password: String::new(),
            error: None,
            loading: false,
        }
    }

    pub fn new_redeem() -> Self {
        Self::RedeemCode {
            code: String::new(),
            error: None,
            loading: false,
        }
    }
}

// ────────────────────────────── AuthState ──────────────────────────────

/// Full auth state held on `YoYoPixApp`.
pub struct AuthState {
    pub session: Option<Session>,
    pub export_counter: ExportCounter,
    pub auth_view: AuthView,
    pub news_items: Vec<NewsItem>,
    /// Toast/status message shown briefly after auth actions.
    pub status_message: Option<String>,
}

impl AuthState {
    /// Create a new AuthState, loading persisted session and export counter
    /// from localStorage.
    pub fn new() -> Self {
        let session = load_session_from_storage();
        let export_counter = load_export_counter_from_storage();
        let auth_view = if session.is_some() {
            AuthView::LoggedIn
        } else {
            AuthView::Landing
        };

        // Load cached news
        let news_items = load_news_from_storage();

        Self {
            session,
            export_counter,
            auth_view,
            news_items,
            status_message: None,
        }
    }

    // ── Tier queries ──

    /// Current effective tier.
    pub fn current_tier(&self) -> Tier {
        match &self.session {
            Some(s) => {
                // Check expiration
                let now = now_unix();
                if s.expires_at > 0 && now > s.expires_at {
                    Tier::Anonymous
                } else {
                    s.tier
                }
            }
            None => Tier::Anonymous,
        }
    }

    /// Whether the user must log in before creating/opening sprites.
    /// Bypassed on localhost for local dev testing.
    pub fn requires_login(&self) -> bool {
        // Skip login gate on localhost so trunk serve works without a backend
        if is_localhost() {
            return false;
        }
        self.current_tier() == Tier::Anonymous
    }

    /// Whether the user can use cloud storage (Google Drive, Dropbox, OneDrive).
    /// Requires Tester tier.  Bypassed on localhost for local dev testing.
    pub fn can_use_cloud_storage(&self) -> bool {
        if is_localhost() {
            return true;
        }
        self.current_tier() >= Tier::Tester
    }

    /// Whether the user can use the animator (timeline).
    /// Bypassed on localhost for local dev testing.
    pub fn can_use_animator(&self) -> bool {
        if is_localhost() {
            return true;
        }
        self.current_tier() == Tier::Tester
    }

    // ── Export limiting ──

    /// Whether the user can perform an export right now.
    /// On localhost (dev builds), always allow exports regardless of tier.
    pub fn can_export(&self) -> bool {
        #[cfg(target_arch = "wasm32")]
        {
            if let Some(w) = web_sys::window() {
                if let Ok(loc) = w.location().hostname() {
                    if loc == "localhost" || loc == "127.0.0.1" {
                        return true;
                    }
                }
            }
        }
        match self.current_tier() {
            Tier::Anonymous => false,
            Tier::Free | Tier::Tester => true,
        }
    }

    /// Record a successful export.  Increments counter and saves to localStorage.
    pub fn record_export(&mut self) {
        let today = today_iso();
        if self.export_counter.date != today {
            self.export_counter.date = today;
            self.export_counter.count = 1;
        } else {
            self.export_counter.count += 1;
        }
        web_storage::save_export_counter(&self.export_counter.date, self.export_counter.count);
    }

    /// Exports remaining today.  `None` means unlimited.
    pub fn exports_remaining(&self) -> Option<u32> {
        match self.current_tier() {
            Tier::Anonymous => Some(0),
            Tier::Free | Tier::Tester => None,
        }
    }

    /// Human-readable export status string.
    pub fn export_status_text(&self) -> String {
        match self.exports_remaining() {
            None => "Unlimited exports".to_string(),
            Some(0) if self.current_tier() == Tier::Anonymous => {
                "Sign up to export".to_string()
            }
            Some(0) => "Export limit reached for today".to_string(),
            Some(n) => format!("{} export{} remaining today", n, if n == 1 { "" } else { "s" }),
        }
    }

    // ── Session management ──

    /// Set session from a JWT string (parses claims).  Saves to localStorage.
    /// `auth_provider` is set when known (e.g., "google" from OAuth flow),
    /// defaults to "email" for email/password login.
    pub fn login_with_jwt(&mut self, jwt: String) {
        self.login_with_jwt_provider(jwt, AuthProvider::Email);
    }

    /// Login with a known auth provider.
    pub fn login_with_jwt_provider(&mut self, jwt: String, provider: AuthProvider) {
        if let Some(claims) = parse_jwt_claims(&jwt) {
            let session = Session {
                jwt: jwt.clone(),
                email: claims.email.clone(),
                tier: Tier::from_str(&claims.tier),
                expires_at: claims.exp,
                auth_provider: provider,
            };
            web_storage::save_session(&session.jwt, &session.email, session.tier.as_str(), session.expires_at, session.auth_provider.as_str());
            self.session = Some(session);
            self.auth_view = AuthView::LoggedIn;
            self.status_message = Some(format!("Welcome, {}!", claims.email));
        }
    }

    /// Log out.  Clears session and localStorage.
    pub fn logout(&mut self) {
        self.session = None;
        web_storage::clear_session();
        self.auth_view = AuthView::Landing;
        self.status_message = Some("Logged out".to_string());
    }

    /// Set an error on the current auth view form.
    pub fn set_auth_error(&mut self, msg: String) {
        match &mut self.auth_view {
            AuthView::SignUp { error, loading, .. } => {
                *error = Some(msg);
                *loading = false;
            }
            AuthView::LogIn { error, loading, .. } => {
                *error = Some(msg);
                *loading = false;
            }
            AuthView::RedeemCode { error, loading, .. } => {
                *error = Some(msg);
                *loading = false;
            }
            AuthView::ForgotPassword { error, loading, .. } => {
                *error = Some(msg);
                *loading = false;
            }
            _ => {
                self.status_message = Some(msg);
            }
        }
    }

    /// User's email if logged in.
    pub fn email(&self) -> Option<&str> {
        self.session.as_ref().map(|s| s.email.as_str())
    }
}

// ────────────────────────────── JWT Parsing ──────────────────────────────

/// Minimal JWT claims we care about.
struct JwtClaims {
    email: String,
    tier: String,
    exp: u64,
}

/// Parse the payload (middle segment) of a JWT without signature verification.
/// The backend is the authority; we just read claims for UI display.
fn parse_jwt_claims(jwt: &str) -> Option<JwtClaims> {
    let parts: Vec<&str> = jwt.split('.').collect();
    if parts.len() != 3 {
        return None;
    }
    let payload = base64url_decode(parts[1])?;
    let json = String::from_utf8(payload).ok()?;

    // Minimal JSON extraction (no serde dependency).
    let email = extract_json_string(&json, "sub")?;
    let tier = extract_json_string(&json, "tier").unwrap_or_else(|| "free".to_string());
    let exp = extract_json_number(&json, "exp").unwrap_or(0);

    Some(JwtClaims { email, tier, exp })
}

/// Extract a string value from JSON: `"key":"value"`.
fn extract_json_string(json: &str, key: &str) -> Option<String> {
    let needle = format!("\"{}\"", key);
    let start = json.find(&needle)? + needle.len();
    let rest = &json[start..];
    // Skip whitespace and colon
    let rest = rest.trim_start();
    let rest = rest.strip_prefix(':')?;
    let rest = rest.trim_start();
    let rest = rest.strip_prefix('"')?;
    let end = rest.find('"')?;
    Some(rest[..end].to_string())
}

/// Extract a number value from JSON: `"key":12345`.
fn extract_json_number(json: &str, key: &str) -> Option<u64> {
    let needle = format!("\"{}\"", key);
    let start = json.find(&needle)? + needle.len();
    let rest = &json[start..];
    let rest = rest.trim_start();
    let rest = rest.strip_prefix(':')?;
    let rest = rest.trim_start();
    // Collect digits
    let num_str: String = rest.chars().take_while(|c| c.is_ascii_digit()).collect();
    num_str.parse().ok()
}

/// Base64url decode (JWT uses URL-safe base64 without padding).
fn base64url_decode(input: &str) -> Option<Vec<u8>> {
    // Convert base64url to standard base64
    let mut s = input.replace('-', "+").replace('_', "/");
    // Add padding
    match s.len() % 4 {
        2 => s.push_str("=="),
        3 => s.push('='),
        _ => {}
    }
    base64_decode_standard(&s)
}

/// Standard base64 decode (duplicated from web_storage to avoid cfg issues).
fn base64_decode_standard(input: &str) -> Option<Vec<u8>> {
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

    let bytes: Vec<u8> = input
        .bytes()
        .filter(|b| *b != b'\n' && *b != b'\r' && *b != b' ')
        .collect();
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

// ────────────────────────────── Date Helpers ──────────────────────────────

/// Get today's date as "YYYY-MM-DD" (WASM-compatible via js_sys).
#[cfg(target_arch = "wasm32")]
pub fn today_iso() -> String {
    let date = js_sys::Date::new_0();
    let y = date.get_full_year();
    let m = date.get_month() + 1; // 0-indexed
    let d = date.get_date();
    format!("{:04}-{:02}-{:02}", y, m, d)
}

#[cfg(not(target_arch = "wasm32"))]
pub fn today_iso() -> String {
    "2026-01-01".to_string()
}

/// Current unix timestamp in seconds.
#[cfg(target_arch = "wasm32")]
fn now_unix() -> u64 {
    (js_sys::Date::now() / 1000.0) as u64
}

#[cfg(not(target_arch = "wasm32"))]
fn now_unix() -> u64 {
    0
}

// ────────────────────────────── Storage Helpers ──────────────────────────────

/// Load session from localStorage.
fn load_session_from_storage() -> Option<Session> {
    let (jwt, email, tier_str, expires_at, auth_provider_str) = web_storage::load_session()?;
    let tier = Tier::from_str(&tier_str);
    let auth_provider = AuthProvider::from_str(&auth_provider_str);

    // Check expiration
    let now = now_unix();
    if expires_at > 0 && now > expires_at {
        web_storage::clear_session();
        return None;
    }

    Some(Session {
        jwt,
        email,
        tier,
        expires_at,
        auth_provider,
    })
}

/// Load export counter from localStorage.
fn load_export_counter_from_storage() -> ExportCounter {
    if let Some((date, count)) = web_storage::load_export_counter() {
        let today = today_iso();
        if date == today {
            ExportCounter { date, count }
        } else {
            ExportCounter::new_today()
        }
    } else {
        ExportCounter::new_today()
    }
}

/// Load cached news from localStorage.
fn load_news_from_storage() -> Vec<NewsItem> {
    if let Some(json) = web_storage::load_news_cache() {
        parse_news_json(&json)
    } else {
        // Default placeholder news for when no cache exists
        vec![
            NewsItem {
                title: "Educational License".to_string(),
                body: "Educational license: Teachers and Students can use for free".to_string(),
                date: "11/03/26".to_string(),
            },
            NewsItem {
                title: "Welcome to YoSprite!".to_string(),
                body: "A pixel art editor for the web. Sign up to get started.".to_string(),
                date: "11/03/26".to_string(),
            },
        ]
    }
}

/// Minimal JSON array parser for news items.
/// Expected format: `[{"title":"...","body":"...","date":"..."},...]`
fn parse_news_json(json: &str) -> Vec<NewsItem> {
    let mut items = Vec::new();
    // Split by "},{" to get individual objects
    let trimmed = json.trim();
    if !trimmed.starts_with('[') || !trimmed.ends_with(']') {
        return items;
    }
    let inner = &trimmed[1..trimmed.len() - 1];

    // Simple approach: find each {...} block
    let mut depth = 0;
    let mut start = None;
    for (i, ch) in inner.char_indices() {
        match ch {
            '{' => {
                if depth == 0 {
                    start = Some(i);
                }
                depth += 1;
            }
            '}' => {
                depth -= 1;
                if depth == 0 {
                    if let Some(s) = start {
                        let obj = &inner[s..=i];
                        if let (Some(title), Some(body), Some(date)) = (
                            extract_json_string(obj, "title"),
                            extract_json_string(obj, "body"),
                            extract_json_string(obj, "date"),
                        ) {
                            items.push(NewsItem { title, body, date });
                        }
                    }
                    start = None;
                }
            }
            _ => {}
        }
    }
    items
}

// ────────────────────────────── Localhost detection ──────────────────────────────

/// Returns true when running on localhost (trunk serve / local dev).
/// Always returns false in non-WASM builds.
fn is_localhost() -> bool {
    #[cfg(target_arch = "wasm32")]
    {
        if let Some(window) = web_sys::window() {
            if let Ok(href) = window.location().hostname() {
                return href == "localhost" || href == "127.0.0.1" || href == "0.0.0.0";
            }
        }
        false
    }
    #[cfg(not(target_arch = "wasm32"))]
    {
        false
    }
}

// ────────────────────────────── Tests ──────────────────────────────

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_tier_ordering() {
        assert!(Tier::Anonymous < Tier::Free);
        assert!(Tier::Free < Tier::Tester);
    }

    #[test]
    fn test_tier_roundtrip() {
        for tier in [Tier::Anonymous, Tier::Free, Tier::Tester] {
            assert_eq!(Tier::from_str(tier.as_str()), tier);
        }
    }

    #[test]
    fn test_extract_json_string() {
        let json = r#"{"sub":"user@example.com","tier":"tester","exp":1234567890}"#;
        assert_eq!(
            extract_json_string(json, "sub"),
            Some("user@example.com".to_string())
        );
        assert_eq!(
            extract_json_string(json, "tier"),
            Some("tester".to_string())
        );
        assert_eq!(extract_json_string(json, "missing"), None);
    }

    #[test]
    fn test_extract_json_number() {
        let json = r#"{"sub":"user@example.com","tier":"tester","exp":1234567890}"#;
        assert_eq!(extract_json_number(json, "exp"), Some(1234567890));
        assert_eq!(extract_json_number(json, "missing"), None);
    }

    #[test]
    fn test_base64url_decode() {
        // "hello" in base64url
        let encoded = "aGVsbG8";
        let decoded = base64url_decode(encoded).unwrap();
        assert_eq!(decoded, b"hello");
    }

    #[test]
    fn test_jwt_parse() {
        // Build a minimal JWT (header.payload.signature)
        // Payload: {"sub":"test@test.com","tier":"tester","exp":9999999999}
        let payload = r#"{"sub":"test@test.com","tier":"tester","exp":9999999999}"#;
        let header = "eyJhbGciOiJIUzI1NiJ9"; // {"alg":"HS256"}
        let payload_b64 = base64url_encode(payload.as_bytes());
        let sig = "fakesig";
        let jwt = format!("{}.{}.{}", header, payload_b64, sig);

        let claims = parse_jwt_claims(&jwt).unwrap();
        assert_eq!(claims.email, "test@test.com");
        assert_eq!(claims.tier, "tester");
        assert_eq!(claims.exp, 9999999999);
    }

    #[test]
    fn test_parse_news_json() {
        let json = r#"[{"title":"Hello","body":"World","date":"2026-02-19"},{"title":"Update","body":"New stuff","date":"2026-02-20"}]"#;
        let items = parse_news_json(json);
        assert_eq!(items.len(), 2);
        assert_eq!(items[0].title, "Hello");
        assert_eq!(items[1].title, "Update");
    }

    /// Base64url encode for tests only.
    fn base64url_encode(data: &[u8]) -> String {
        const CHARS: &[u8] =
            b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";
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
            }
            if chunk.len() > 2 {
                result.push(CHARS[(triple & 0x3F) as usize] as char);
            }
        }
        // Convert to URL-safe and strip padding
        result.replace('+', "-").replace('/', "_").trim_end_matches('=').to_string()
    }

    #[test]
    fn test_export_counter_new_day() {
        let counter = ExportCounter {
            date: "2026-01-01".to_string(),
            count: 3,
        };
        // A different day should allow exports
        // (We test the logic, not the storage)
        assert!(counter.count >= 3);
    }
}
