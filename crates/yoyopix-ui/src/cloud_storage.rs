//! Cloud storage integration (Dropbox, Google Drive).
//!
//! WASM-only — uses browser fetch API + OAuth popup for each provider.
//! Results are pushed to the `pending_io` queue and picked up by `drain_pending_io`.

use wasm_bindgen::prelude::*;
use wasm_bindgen::JsCast;
use wasm_bindgen_futures::JsFuture;
use web_sys::{Headers, Request, RequestInit, Response};
use std::sync::{Arc, Mutex};
use js_sys::{Reflect, Uint8Array};

use crate::app::WebIoMessage;

// ── Types ────────────────────────────────────────────────────────────

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum CloudProvider {
    Dropbox,
    GoogleDrive,
}

impl CloudProvider {
    pub fn label(self) -> &'static str {
        match self {
            CloudProvider::Dropbox => "Dropbox",
            CloudProvider::GoogleDrive => "Google Drive",
        }
    }

    pub fn storage_key(self) -> &'static str {
        match self {
            CloudProvider::Dropbox => "yosprite_cloud_dropbox",
            CloudProvider::GoogleDrive => "yosprite_cloud_gdrive",
        }
    }
}

/// A file entry returned by a cloud provider's list operation.
#[derive(Clone, Debug)]
pub struct CloudFileEntry {
    pub name: String,
    pub path: String,
    pub modified: String,
    pub size_bytes: u64,
    pub is_folder: bool,
}

/// A breadcrumb entry for folder navigation.
#[derive(Clone, Debug)]
pub struct BreadcrumbEntry {
    pub name: String,
    pub path: String, // Dropbox: folder path like "/Projects", GDrive: folder ID
}

/// State for the cloud file browser dialog.
pub struct CloudDialog {
    pub open: bool,
    pub mode: CloudDialogMode,
    pub provider: CloudProvider,
    pub files: Vec<CloudFileEntry>,
    pub selected_index: Option<usize>,
    pub save_filename: String,
    pub loading: bool,
    pub error: Option<String>,
    // Folder navigation
    pub breadcrumb: Vec<BreadcrumbEntry>,
    // Inline folder creation
    pub creating_folder: bool,
    pub new_folder_name: String,
    // Rename state
    pub renaming_index: Option<usize>,
    pub rename_text: String,
    // Delete confirmation
    pub confirm_delete_index: Option<usize>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum CloudDialogMode {
    Open,
    Save,
}

impl CloudDialog {
    /// The current folder path (Dropbox) or folder ID (Google Drive).
    pub fn current_folder_path(&self) -> &str {
        self.breadcrumb.last().map(|b| b.path.as_str()).unwrap_or("")
    }

    /// For Google Drive, the current parent folder ID.
    pub fn current_folder_id(&self) -> &str {
        self.breadcrumb.last().map(|b| b.path.as_str()).unwrap_or("root")
    }
}

impl Default for CloudDialog {
    fn default() -> Self {
        Self {
            open: false,
            mode: CloudDialogMode::Open,
            provider: CloudProvider::Dropbox,
            files: Vec::new(),
            selected_index: None,
            save_filename: String::new(),
            loading: false,
            error: None,
            breadcrumb: Vec::new(),
            creating_folder: false,
            new_folder_name: String::new(),
            renaming_index: None,
            rename_text: String::new(),
            confirm_delete_index: None,
        }
    }
}

// ── Token persistence ────────────────────────────────────────────────

fn get_storage() -> Option<web_sys::Storage> {
    web_sys::window()?.local_storage().ok()?
}

/// Save a cloud token to localStorage.
pub fn save_cloud_token(provider: CloudProvider, token: &str) {
    if let Some(storage) = get_storage() {
        let _ = storage.set_item(provider.storage_key(), token);
    }
}

/// Load a cloud token from localStorage.
pub fn load_cloud_token(provider: CloudProvider) -> Option<String> {
    let storage = get_storage()?;
    storage.get_item(provider.storage_key()).ok()?
}

/// Clear a cloud token from localStorage.
pub fn clear_cloud_token(provider: CloudProvider) {
    if let Some(storage) = get_storage() {
        let _ = storage.remove_item(provider.storage_key());
    }
}

/// Check if a provider has a stored token.
pub fn is_connected(provider: CloudProvider) -> bool {
    load_cloud_token(provider).is_some()
}

// ── HTTP helpers ─────────────────────────────────────────────────────

async fn fetch_with_bearer(
    method: &str,
    url: &str,
    token: &str,
    extra_headers: &[(&str, &str)],
    body: Option<&[u8]>,
) -> Result<(u16, Vec<u8>), String> {
    let opts = RequestInit::new();
    opts.set_method(method);

    let headers = Headers::new().map_err(|e| format!("{:?}", e))?;
    headers
        .set("Authorization", &format!("Bearer {}", token))
        .map_err(|e| format!("{:?}", e))?;
    for (k, v) in extra_headers {
        headers.set(k, v).map_err(|e| format!("{:?}", e))?;
    }
    opts.set_headers(&headers);

    if let Some(data) = body {
        let uint8 = Uint8Array::from(data);
        opts.set_body(&uint8);
    }

    let request =
        Request::new_with_str_and_init(url, &opts).map_err(|e| format!("{:?}", e))?;

    let window = web_sys::window().ok_or("no window")?;
    let resp_value = JsFuture::from(window.fetch_with_request(&request))
        .await
        .map_err(|e| format!("{:?}", e))?;

    let resp: Response = resp_value
        .dyn_into()
        .map_err(|_| "response is not a Response".to_string())?;

    let status = resp.status();

    let ab = JsFuture::from(resp.array_buffer().map_err(|e| format!("{:?}", e))?)
        .await
        .map_err(|e| format!("{:?}", e))?;
    let uint8 = Uint8Array::new(&ab);
    let bytes = uint8.to_vec();

    Ok((status, bytes))
}

async fn fetch_text_with_bearer(
    method: &str,
    url: &str,
    token: &str,
    extra_headers: &[(&str, &str)],
    body_str: Option<&str>,
) -> Result<(u16, String), String> {
    let opts = RequestInit::new();
    opts.set_method(method);

    let headers = Headers::new().map_err(|e| format!("{:?}", e))?;
    headers
        .set("Authorization", &format!("Bearer {}", token))
        .map_err(|e| format!("{:?}", e))?;
    for (k, v) in extra_headers {
        headers.set(k, v).map_err(|e| format!("{:?}", e))?;
    }
    opts.set_headers(&headers);

    if let Some(s) = body_str {
        opts.set_body(&JsValue::from_str(s));
    }

    let request =
        Request::new_with_str_and_init(url, &opts).map_err(|e| format!("{:?}", e))?;

    let window = web_sys::window().ok_or("no window")?;
    let resp_value = JsFuture::from(window.fetch_with_request(&request))
        .await
        .map_err(|e| format!("{:?}", e))?;

    let resp: Response = resp_value
        .dyn_into()
        .map_err(|_| "response is not a Response".to_string())?;

    let status = resp.status();
    let text = JsFuture::from(resp.text().map_err(|e| format!("{:?}", e))?)
        .await
        .map_err(|e| format!("{:?}", e))?;
    let body = text.as_string().unwrap_or_default();

    Ok((status, body))
}

// ── Minimal JSON extraction (no serde) ───────────────────────────────

fn extract_json_string(json: &str, key: &str) -> Option<String> {
    let needle = format!("\"{}\"", key);
    let start = json.find(&needle)? + needle.len();
    let rest = &json[start..];
    let rest = rest.trim_start();
    let rest = rest.strip_prefix(':')?;
    let rest = rest.trim_start();
    let rest = rest.strip_prefix('"')?;
    let end = rest.find('"')?;
    Some(rest[..end].to_string())
}

fn extract_json_number(json: &str, key: &str) -> Option<u64> {
    let needle = format!("\"{}\"", key);
    let start = json.find(&needle)? + needle.len();
    let rest = &json[start..];
    let rest = rest.trim_start();
    let rest = rest.strip_prefix(':')?;
    let rest = rest.trim_start();
    let num_end = rest.find(|c: char| !c.is_ascii_digit()).unwrap_or(rest.len());
    rest[..num_end].parse().ok()
}

fn json_escape(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    for ch in s.chars() {
        match ch {
            '"' => out.push_str("\\\""),
            '\\' => out.push_str("\\\\"),
            '\n' => out.push_str("\\n"),
            '\r' => out.push_str("\\r"),
            '\t' => out.push_str("\\t"),
            c => out.push(c),
        }
    }
    out
}

// ── OAuth popup helper ───────────────────────────────────────────────

/// Open a popup window for OAuth, poll for the redirect, and extract
/// the access_token from the URL fragment (implicit grant) or query (code grant).
async fn oauth_popup(auth_url: &str, redirect_prefix: &str) -> Result<String, String> {
    let window = web_sys::window().ok_or("no window")?;

    // Open popup
    let popup = window
        .open_with_url_and_target_and_features(
            auth_url,
            "_blank",
            "width=600,height=700,popup=yes",
        )
        .map_err(|e| format!("{:?}", e))?
        .ok_or("popup blocked — please allow popups for this site")?;

    // Poll the popup's URL until we see the redirect
    let poll_result: Result<String, String> = async {
        loop {
            // Wait a bit between polls
            let promise = js_sys::Promise::new(&mut |resolve, _| {
                let _ = window.set_timeout_with_callback_and_timeout_and_arguments_0(
                    &resolve, 500,
                );
            });
            JsFuture::from(promise).await.map_err(|e| format!("{:?}", e))?;

            // Check if popup was closed by user
            let closed = Reflect::get(&popup, &"closed".into())
                .map_err(|e| format!("{:?}", e))?
                .as_bool()
                .unwrap_or(true);

            if closed {
                return Err("Authorization cancelled".to_string());
            }

            // Try to read the popup's URL (will throw cross-origin error until redirect)
            let href = (|| -> Option<String> {
                let location = Reflect::get(&popup, &"location".into()).ok()?;
                let href = Reflect::get(&location, &"href".into()).ok()?;
                href.as_string()
            })();

            if let Some(href) = href {
                if href.starts_with(redirect_prefix) || href.contains("access_token=") {
                    let _ = popup.close();

                    // Extract access_token from URL fragment (#access_token=...)
                    if let Some(frag) = href.split('#').nth(1) {
                        for param in frag.split('&') {
                            if let Some(token) = param.strip_prefix("access_token=") {
                                return Ok(token.to_string());
                            }
                        }
                    }
                    // Or from query string (?access_token=...)
                    if let Some(query) = href.split('?').nth(1) {
                        let query = query.split('#').next().unwrap_or(query);
                        for param in query.split('&') {
                            if let Some(token) = param.strip_prefix("access_token=") {
                                return Ok(token.to_string());
                            }
                        }
                    }

                    return Err("No access_token found in redirect URL".to_string());
                }
            }
        }
    }
    .await;

    poll_result
}

// ── Dropbox API ──────────────────────────────────────────────────────

// Placeholder app key — must be replaced with real one from Dropbox developer console
const DROPBOX_APP_KEY: &str = "m2xt0k8mv9lw35k";

fn dropbox_redirect_uri() -> String {
    let window = web_sys::window().unwrap();
    let origin = window.location().origin().unwrap_or_default();
    format!("{}/auth_callback.html", origin)
}

/// Authenticate with Dropbox via OAuth implicit grant popup.
pub async fn dropbox_auth() -> Result<String, String> {
    let redirect = dropbox_redirect_uri();
    let auth_url = format!(
        "https://www.dropbox.com/oauth2/authorize?client_id={}&response_type=token&redirect_uri={}",
        DROPBOX_APP_KEY,
        js_sys::encode_uri_component(&redirect)
    );
    let token = oauth_popup(&auth_url, &redirect).await?;
    save_cloud_token(CloudProvider::Dropbox, &token);
    Ok(token)
}

/// Get the Dropbox token (from cache or via auth popup).
pub async fn dropbox_get_token() -> Result<String, String> {
    if let Some(token) = load_cloud_token(CloudProvider::Dropbox) {
        // Verify the token is still valid with a quick account info call
        let (status, _) = fetch_text_with_bearer(
            "POST",
            "https://api.dropboxapi.com/2/users/get_current_account",
            &token,
            &[],
            Some("null"),
        )
        .await?;
        if status == 200 {
            return Ok(token);
        }
        // Token expired, clear and re-auth
        clear_cloud_token(CloudProvider::Dropbox);
    }
    dropbox_auth().await
}

/// List files and folders in a Dropbox folder.
pub async fn dropbox_list_files(token: &str, folder_path: &str) -> Result<Vec<CloudFileEntry>, String> {
    let body = format!(
        r#"{{"path":"{}","recursive":false}}"#,
        json_escape(folder_path),
    );
    let (status, resp) = fetch_text_with_bearer(
        "POST",
        "https://api.dropboxapi.com/2/files/list_folder",
        token,
        &[("Content-Type", "application/json")],
        Some(&body),
    )
    .await?;

    if status != 200 {
        return Err(format!("Dropbox list failed ({}): {}", status, resp));
    }

    // Parse entries from response JSON (minimal parsing)
    let mut files = Vec::new();
    let mut search_from = 0;
    while let Some(pos) = resp[search_from..].find("\"name\"") {
        let abs_pos = search_from + pos;
        let entry_start = resp[..abs_pos].rfind('{').unwrap_or(0);
        let entry_slice = &resp[entry_start..];

        if let Some(tag) = extract_json_string(entry_slice, ".tag") {
            let name = extract_json_string(entry_slice, "name").unwrap_or_default();
            let path = extract_json_string(entry_slice, "path_display")
                .or_else(|| extract_json_string(entry_slice, "path_lower"))
                .unwrap_or_default();

            if tag == "folder" {
                files.push(CloudFileEntry {
                    name,
                    path,
                    modified: String::new(),
                    size_bytes: 0,
                    is_folder: true,
                });
            } else if tag == "file" {
                let modified = extract_json_string(entry_slice, "client_modified")
                    .unwrap_or_default();
                let size = extract_json_number(entry_slice, "size").unwrap_or(0);

                // Only show sprite-related files
                let lower = name.to_lowercase();
                if lower.ends_with(".yoyo")
                    || lower.ends_with(".png")
                    || lower.ends_with(".gif")
                    || lower.ends_with(".ase")
                    || lower.ends_with(".aseprite")
                {
                    files.push(CloudFileEntry {
                        name,
                        path,
                        modified,
                        size_bytes: size,
                        is_folder: false,
                    });
                }
            }
        }
        search_from = abs_pos + 6;
    }

    // Sort: folders first (alphabetical), then files (newest first)
    files.sort_by(|a, b| {
        match (a.is_folder, b.is_folder) {
            (true, false) => std::cmp::Ordering::Less,
            (false, true) => std::cmp::Ordering::Greater,
            (true, true) => a.name.to_lowercase().cmp(&b.name.to_lowercase()),
            (false, false) => b.modified.cmp(&a.modified),
        }
    });
    Ok(files)
}

/// Upload a file to Dropbox at {folder_path}/{filename}.
pub async fn dropbox_upload(
    token: &str,
    data: &[u8],
    folder_path: &str,
    filename: &str,
) -> Result<String, String> {
    let full_path = if folder_path.is_empty() {
        format!("/{}", filename)
    } else {
        format!("{}/{}", folder_path, filename)
    };
    let api_arg = format!(
        r#"{{"path":"{}", "mode":"overwrite", "autorename":false, "mute":false}}"#,
        json_escape(&full_path),
    );

    let (status, resp) = fetch_with_bearer(
        "POST",
        "https://content.dropboxapi.com/2/files/upload",
        token,
        &[
            ("Content-Type", "application/octet-stream"),
            ("Dropbox-API-Arg", &api_arg),
        ],
        Some(data),
    )
    .await?;

    if status != 200 {
        let body = String::from_utf8_lossy(&resp);
        return Err(format!("Dropbox upload failed ({}): {}", status, body));
    }

    Ok(filename.to_string())
}

/// Download a file from Dropbox by path.
pub async fn dropbox_download(
    token: &str,
    path: &str,
) -> Result<(Vec<u8>, String), String> {
    let api_arg = format!(r#"{{"path":"{}"}}"#, json_escape(path));

    let (status, bytes) = fetch_with_bearer(
        "POST",
        "https://content.dropboxapi.com/2/files/download",
        token,
        &[("Dropbox-API-Arg", &api_arg)],
        None,
    )
    .await?;

    if status != 200 {
        let body = String::from_utf8_lossy(&bytes);
        return Err(format!("Dropbox download failed ({}): {}", status, body));
    }

    // Extract filename from path
    let filename = path.rsplit('/').next().unwrap_or("unknown").to_string();
    Ok((bytes, filename))
}

// ── Google Drive API ─────────────────────────────────────────────────

const GDRIVE_CLIENT_ID: &str = "784127587876-br8ihh3s7acvum2irki9rg5jgspkocrf.apps.googleusercontent.com";
const GDRIVE_SCOPE: &str = "https://www.googleapis.com/auth/drive.file";

fn gdrive_redirect_uri() -> String {
    let window = web_sys::window().unwrap();
    let origin = window.location().origin().unwrap_or_default();
    format!("{}/auth_callback.html", origin)
}

/// Authenticate with Google Drive via OAuth implicit grant popup.
pub async fn gdrive_auth() -> Result<String, String> {
    let redirect = gdrive_redirect_uri();
    let auth_url = format!(
        "https://accounts.google.com/o/oauth2/v2/auth?client_id={}&redirect_uri={}&response_type=token&scope={}&include_granted_scopes=true",
        GDRIVE_CLIENT_ID,
        js_sys::encode_uri_component(&redirect),
        js_sys::encode_uri_component(GDRIVE_SCOPE),
    );
    let token = oauth_popup(&auth_url, &redirect).await?;
    save_cloud_token(CloudProvider::GoogleDrive, &token);
    Ok(token)
}

/// Get the Google Drive token (from cache or via auth popup).
pub async fn gdrive_get_token() -> Result<String, String> {
    if let Some(token) = load_cloud_token(CloudProvider::GoogleDrive) {
        // Quick validation
        let (status, _) = fetch_text_with_bearer(
            "GET",
            "https://www.googleapis.com/drive/v3/about?fields=user",
            &token,
            &[],
            None,
        )
        .await?;
        if status == 200 {
            return Ok(token);
        }
        clear_cloud_token(CloudProvider::GoogleDrive);
    }
    gdrive_auth().await
}

/// List files and folders in a Google Drive folder.
pub async fn gdrive_list_files(token: &str, parent_id: &str) -> Result<Vec<CloudFileEntry>, String> {
    let parent = if parent_id.is_empty() { "root" } else { parent_id };
    let query = format!(
        "'{}' in parents and trashed = false",
        parent,
    );
    let url = format!(
        "https://www.googleapis.com/drive/v3/files?q={}&fields=files(id,name,mimeType,modifiedTime,size)&orderBy=folder,modifiedTime desc&pageSize=200",
        js_sys::encode_uri_component(&query),
    );

    let (status, resp) = fetch_text_with_bearer("GET", &url, token, &[], None).await?;

    if status != 200 {
        return Err(format!("Google Drive list failed ({}): {}", status, resp));
    }

    let mut files = Vec::new();
    let mut search_from = 0;
    while let Some(pos) = resp[search_from..].find("\"id\"") {
        let abs_pos = search_from + pos;
        let entry_start = resp[..abs_pos].rfind('{').unwrap_or(0);
        let entry_slice = &resp[entry_start..];

        let id = extract_json_string(entry_slice, "id").unwrap_or_default();
        let name = extract_json_string(entry_slice, "name").unwrap_or_default();
        let mime = extract_json_string(entry_slice, "mimeType").unwrap_or_default();
        let modified = extract_json_string(entry_slice, "modifiedTime").unwrap_or_default();
        let size = extract_json_number(entry_slice, "size").unwrap_or(0);

        if name.is_empty() {
            search_from = abs_pos + 4;
            continue;
        }

        let is_folder = mime == "application/vnd.google-apps.folder";

        if is_folder {
            files.push(CloudFileEntry {
                name,
                path: id,
                modified,
                size_bytes: 0,
                is_folder: true,
            });
        } else {
            // Only show sprite-related files
            let lower = name.to_lowercase();
            if lower.ends_with(".yoyo")
                || lower.ends_with(".png")
                || lower.ends_with(".gif")
                || lower.ends_with(".ase")
                || lower.ends_with(".aseprite")
            {
                files.push(CloudFileEntry {
                    name,
                    path: id,
                    modified,
                    size_bytes: size,
                    is_folder: false,
                });
            }
        }
        search_from = abs_pos + 4;
    }

    // Sort: folders first (alphabetical), then files (newest first)
    files.sort_by(|a, b| {
        match (a.is_folder, b.is_folder) {
            (true, false) => std::cmp::Ordering::Less,
            (false, true) => std::cmp::Ordering::Greater,
            (true, true) => a.name.to_lowercase().cmp(&b.name.to_lowercase()),
            (false, false) => b.modified.cmp(&a.modified),
        }
    });
    Ok(files)
}

/// Upload a file to Google Drive in a specific folder.
pub async fn gdrive_upload(
    token: &str,
    data: &[u8],
    parent_id: &str,
    filename: &str,
) -> Result<String, String> {
    // Multipart upload: metadata + file content
    let boundary = "yosprite_boundary_12345";
    let metadata = if parent_id.is_empty() || parent_id == "root" {
        format!(r#"{{"name":"{}"}}"#, json_escape(filename))
    } else {
        format!(r#"{{"name":"{}","parents":["{}"]}}"#, json_escape(filename), json_escape(parent_id))
    };

    let mut body = Vec::new();
    body.extend_from_slice(format!("--{}\r\n", boundary).as_bytes());
    body.extend_from_slice(b"Content-Type: application/json; charset=UTF-8\r\n\r\n");
    body.extend_from_slice(metadata.as_bytes());
    body.extend_from_slice(format!("\r\n--{}\r\n", boundary).as_bytes());
    body.extend_from_slice(b"Content-Type: application/octet-stream\r\n\r\n");
    body.extend_from_slice(data);
    body.extend_from_slice(format!("\r\n--{}--\r\n", boundary).as_bytes());

    let content_type = format!("multipart/related; boundary={}", boundary);

    let (status, resp) = fetch_with_bearer(
        "POST",
        "https://www.googleapis.com/upload/drive/v3/files?uploadType=multipart",
        token,
        &[("Content-Type", &content_type)],
        Some(&body),
    )
    .await?;

    if status != 200 {
        let body_str = String::from_utf8_lossy(&resp);
        return Err(format!("Google Drive upload failed ({}): {}", status, body_str));
    }

    Ok(filename.to_string())
}

/// Download a file from Google Drive by file ID.
pub async fn gdrive_download(
    token: &str,
    file_id: &str,
    filename: &str,
) -> Result<(Vec<u8>, String), String> {
    let url = format!(
        "https://www.googleapis.com/drive/v3/files/{}?alt=media",
        file_id
    );

    let (status, bytes) = fetch_with_bearer("GET", &url, token, &[], None).await?;

    if status != 200 {
        let body = String::from_utf8_lossy(&bytes);
        return Err(format!("Google Drive download failed ({}): {}", status, body));
    }

    Ok((bytes, filename.to_string()))
}

// ── Folder management API ────────────────────────────────────────────

/// Create a folder in Dropbox.
pub async fn dropbox_create_folder(token: &str, parent_path: &str, name: &str) -> Result<(), String> {
    let full_path = if parent_path.is_empty() {
        format!("/{}", name)
    } else {
        format!("{}/{}", parent_path, name)
    };
    let body = format!(r#"{{"path":"{}","autorename":false}}"#, json_escape(&full_path));
    let (status, resp) = fetch_text_with_bearer(
        "POST",
        "https://api.dropboxapi.com/2/files/create_folder_v2",
        token,
        &[("Content-Type", "application/json")],
        Some(&body),
    ).await?;
    if status != 200 {
        return Err(format!("Dropbox create folder failed ({}): {}", status, resp));
    }
    Ok(())
}

/// Create a folder in Google Drive.
pub async fn gdrive_create_folder(token: &str, parent_id: &str, name: &str) -> Result<(), String> {
    let parent = if parent_id.is_empty() { "root" } else { parent_id };
    let body = format!(
        r#"{{"name":"{}","mimeType":"application/vnd.google-apps.folder","parents":["{}"]}}"#,
        json_escape(name),
        json_escape(parent),
    );
    let (status, resp) = fetch_with_bearer(
        "POST",
        "https://www.googleapis.com/drive/v3/files",
        token,
        &[("Content-Type", "application/json")],
        Some(body.as_bytes()),
    ).await?;
    if status != 200 {
        let body_str = String::from_utf8_lossy(&resp);
        return Err(format!("Google Drive create folder failed ({}): {}", status, body_str));
    }
    Ok(())
}

/// Delete a file or folder in Dropbox.
pub async fn dropbox_delete(token: &str, path: &str) -> Result<(), String> {
    let body = format!(r#"{{"path":"{}"}}"#, json_escape(path));
    let (status, resp) = fetch_text_with_bearer(
        "POST",
        "https://api.dropboxapi.com/2/files/delete_v2",
        token,
        &[("Content-Type", "application/json")],
        Some(&body),
    ).await?;
    if status != 200 {
        return Err(format!("Dropbox delete failed ({}): {}", status, resp));
    }
    Ok(())
}

/// Delete a file or folder in Google Drive.
pub async fn gdrive_delete(token: &str, file_id: &str) -> Result<(), String> {
    let url = format!("https://www.googleapis.com/drive/v3/files/{}", file_id);
    let (status, resp) = fetch_text_with_bearer("DELETE", &url, token, &[], None).await?;
    // 204 No Content = success for delete
    if status != 204 && status != 200 {
        return Err(format!("Google Drive delete failed ({}): {}", status, resp));
    }
    Ok(())
}

/// Rename (move) a file or folder in Dropbox.
pub async fn dropbox_rename(token: &str, from_path: &str, to_path: &str) -> Result<(), String> {
    let body = format!(
        r#"{{"from_path":"{}","to_path":"{}"}}"#,
        json_escape(from_path),
        json_escape(to_path),
    );
    let (status, resp) = fetch_text_with_bearer(
        "POST",
        "https://api.dropboxapi.com/2/files/move_v2",
        token,
        &[("Content-Type", "application/json")],
        Some(&body),
    ).await?;
    if status != 200 {
        return Err(format!("Dropbox rename failed ({}): {}", status, resp));
    }
    Ok(())
}

/// Rename a file or folder in Google Drive.
pub async fn gdrive_rename(token: &str, file_id: &str, new_name: &str) -> Result<(), String> {
    let url = format!("https://www.googleapis.com/drive/v3/files/{}", file_id);
    let body = format!(r#"{{"name":"{}"}}"#, json_escape(new_name));
    let (status, resp) = fetch_with_bearer(
        "PATCH",
        &url,
        token,
        &[("Content-Type", "application/json")],
        Some(body.as_bytes()),
    ).await?;
    if status != 200 {
        let body_str = String::from_utf8_lossy(&resp);
        return Err(format!("Google Drive rename failed ({}): {}", status, body_str));
    }
    Ok(())
}

// ── Async dispatch (spawn_local) ─────────────────────────────────────

/// Start a cloud file list operation. Results arrive via `WebIoMessage::CloudFileList`.
pub(crate) fn cloud_list_files(
    provider: CloudProvider,
    folder_path: String,
    queue: Arc<Mutex<Vec<WebIoMessage>>>,
    ctx: Option<egui::Context>,
) {
    wasm_bindgen_futures::spawn_local(async move {
        let result = async {
            match provider {
                CloudProvider::Dropbox => {
                    let token = dropbox_get_token().await?;
                    dropbox_list_files(&token, &folder_path).await
                }
                CloudProvider::GoogleDrive => {
                    let token = gdrive_get_token().await?;
                    gdrive_list_files(&token, &folder_path).await
                }
            }
        }
        .await;

        let msg = match result {
            Ok(files) => WebIoMessage::CloudFileList { provider, files },
            Err(e) => WebIoMessage::CloudError { message: format!("{}: {}", provider.label(), e) },
        };

        queue.lock().unwrap().push(msg);
        if let Some(ctx) = &ctx {
            ctx.request_repaint();
        }
    });
}

/// Start a cloud upload operation. Results arrive via `WebIoMessage::CloudSaved`.
pub(crate) fn cloud_upload(
    provider: CloudProvider,
    data: Vec<u8>,
    folder_path: String,
    filename: String,
    queue: Arc<Mutex<Vec<WebIoMessage>>>,
    ctx: Option<egui::Context>,
) {
    wasm_bindgen_futures::spawn_local(async move {
        let result = async {
            match provider {
                CloudProvider::Dropbox => {
                    let token = dropbox_get_token().await?;
                    dropbox_upload(&token, &data, &folder_path, &filename).await
                }
                CloudProvider::GoogleDrive => {
                    let token = gdrive_get_token().await?;
                    gdrive_upload(&token, &data, &folder_path, &filename).await
                }
            }
        }
        .await;

        let msg = match result {
            Ok(name) => WebIoMessage::CloudSaved {
                file_name: name,
                provider,
            },
            Err(e) => WebIoMessage::CloudError {
                message: format!("{}: {}", provider.label(), e),
            },
        };

        queue.lock().unwrap().push(msg);
        if let Some(ctx) = &ctx {
            ctx.request_repaint();
        }
    });
}

/// Start a cloud download operation. Results arrive via `WebIoMessage::CloudDownloaded`.
pub(crate) fn cloud_download(
    provider: CloudProvider,
    path: String,
    filename: String,
    queue: Arc<Mutex<Vec<WebIoMessage>>>,
    ctx: Option<egui::Context>,
) {
    wasm_bindgen_futures::spawn_local(async move {
        let result = async {
            match provider {
                CloudProvider::Dropbox => {
                    let token = dropbox_get_token().await?;
                    dropbox_download(&token, &path).await
                }
                CloudProvider::GoogleDrive => {
                    let token = gdrive_get_token().await?;
                    gdrive_download(&token, &path, &filename).await
                }
            }
        }
        .await;

        let msg = match result {
            Ok((bytes, name)) => WebIoMessage::CloudDownloaded {
                bytes,
                file_name: name,
                provider,
            },
            Err(e) => WebIoMessage::CloudError {
                message: format!("{}: {}", provider.label(), e),
            },
        };

        queue.lock().unwrap().push(msg);
        if let Some(ctx) = &ctx {
            ctx.request_repaint();
        }
    });
}

/// Start a cloud create-folder operation. Results arrive via `WebIoMessage::CloudFolderCreated`.
pub(crate) fn cloud_create_folder(
    provider: CloudProvider,
    parent_path: String,
    name: String,
    queue: Arc<Mutex<Vec<WebIoMessage>>>,
    ctx: Option<egui::Context>,
) {
    wasm_bindgen_futures::spawn_local(async move {
        let result = async {
            match provider {
                CloudProvider::Dropbox => {
                    let token = dropbox_get_token().await?;
                    dropbox_create_folder(&token, &parent_path, &name).await
                }
                CloudProvider::GoogleDrive => {
                    let token = gdrive_get_token().await?;
                    gdrive_create_folder(&token, &parent_path, &name).await
                }
            }
        }
        .await;

        let msg = match result {
            Ok(()) => WebIoMessage::CloudFolderCreated { provider },
            Err(e) => WebIoMessage::CloudError {
                message: format!("{}: {}", provider.label(), e),
            },
        };

        queue.lock().unwrap().push(msg);
        if let Some(ctx) = &ctx {
            ctx.request_repaint();
        }
    });
}

/// Start a cloud delete operation. Results arrive via `WebIoMessage::CloudFolderDeleted`.
pub(crate) fn cloud_delete_entry(
    provider: CloudProvider,
    path: String,
    queue: Arc<Mutex<Vec<WebIoMessage>>>,
    ctx: Option<egui::Context>,
) {
    wasm_bindgen_futures::spawn_local(async move {
        let result = async {
            match provider {
                CloudProvider::Dropbox => {
                    let token = dropbox_get_token().await?;
                    dropbox_delete(&token, &path).await
                }
                CloudProvider::GoogleDrive => {
                    let token = gdrive_get_token().await?;
                    gdrive_delete(&token, &path).await
                }
            }
        }
        .await;

        let msg = match result {
            Ok(()) => WebIoMessage::CloudFolderDeleted { provider },
            Err(e) => WebIoMessage::CloudError {
                message: format!("{}: {}", provider.label(), e),
            },
        };

        queue.lock().unwrap().push(msg);
        if let Some(ctx) = &ctx {
            ctx.request_repaint();
        }
    });
}

/// Start a cloud rename operation. Results arrive via `WebIoMessage::CloudFolderRenamed`.
pub(crate) fn cloud_rename_entry(
    provider: CloudProvider,
    path: String,
    new_name: String,
    queue: Arc<Mutex<Vec<WebIoMessage>>>,
    ctx: Option<egui::Context>,
) {
    wasm_bindgen_futures::spawn_local(async move {
        let result = async {
            match provider {
                CloudProvider::Dropbox => {
                    let token = dropbox_get_token().await?;
                    // For Dropbox, new_name is the new full path
                    dropbox_rename(&token, &path, &new_name).await
                }
                CloudProvider::GoogleDrive => {
                    let token = gdrive_get_token().await?;
                    // For Google Drive, path = file ID, new_name = new display name
                    gdrive_rename(&token, &path, &new_name).await
                }
            }
        }
        .await;

        let msg = match result {
            Ok(()) => WebIoMessage::CloudFolderRenamed { provider },
            Err(e) => WebIoMessage::CloudError {
                message: format!("{}: {}", provider.label(), e),
            },
        };

        queue.lock().unwrap().push(msg);
        if let Some(ctx) = &ctx {
            ctx.request_repaint();
        }
    });
}
