//! HTTP API client for authentication endpoints.
//!
//! WASM-only — uses web_sys fetch API via `wasm_bindgen_futures::spawn_local`.
//! Results are pushed to the `pending_io` queue and picked up by `drain_pending_io`.

use wasm_bindgen::prelude::*;
use wasm_bindgen::JsCast;
use wasm_bindgen_futures::JsFuture;
use web_sys::{Headers, Request, RequestInit, Response};
use std::sync::{Arc, Mutex};

use crate::app::WebIoMessage;

// ── HTTP helpers ──────────────────────────────────────────────────────

async fn post_json(url: &str, body: &str) -> Result<(u16, String), String> {
    let opts = RequestInit::new();
    opts.set_method("POST");

    let headers = Headers::new().map_err(|e| format!("{:?}", e))?;
    headers
        .set("Content-Type", "application/json")
        .map_err(|e| format!("{:?}", e))?;
    opts.set_headers(&headers);
    opts.set_body(&JsValue::from_str(body));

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

    let body_str = text.as_string().unwrap_or_default();
    Ok((status, body_str))
}

async fn post_json_authed(
    url: &str,
    body: &str,
    jwt: &str,
) -> Result<(u16, String), String> {
    let opts = RequestInit::new();
    opts.set_method("POST");

    let headers = Headers::new().map_err(|e| format!("{:?}", e))?;
    headers
        .set("Content-Type", "application/json")
        .map_err(|e| format!("{:?}", e))?;
    headers
        .set("Authorization", &format!("Bearer {}", jwt))
        .map_err(|e| format!("{:?}", e))?;
    opts.set_headers(&headers);
    opts.set_body(&JsValue::from_str(body));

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

    let body_str = text.as_string().unwrap_or_default();
    Ok((status, body_str))
}

// ── JSON extraction (minimal, no serde) ──────────────────────────────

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

// ── Escape a string for safe JSON embedding ──────────────────────────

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

// ── Public API functions ─────────────────────────────────────────────

fn push_result(
    queue: &Arc<Mutex<Vec<WebIoMessage>>>,
    ctx: &Option<egui::Context>,
    jwt: Option<String>,
    error: Option<String>,
) {
    queue
        .lock()
        .unwrap()
        .push(WebIoMessage::AuthResult { jwt, error });
    if let Some(ctx) = ctx {
        ctx.request_repaint();
    }
}

/// Fire signup request asynchronously.
pub(crate) fn api_signup(
    email: String,
    password: String,
    marketing_opt_in: bool,
    queue: Arc<Mutex<Vec<WebIoMessage>>>,
    ctx: Option<egui::Context>,
) {
    wasm_bindgen_futures::spawn_local(async move {
        let body = format!(
            r#"{{"email":"{}","password":"{}","marketing_opt_in":{}}}"#,
            json_escape(&email),
            json_escape(&password),
            marketing_opt_in,
        );
        match post_json("/api/auth/signup", &body).await {
            Ok((status, resp)) => {
                if status == 201 || status == 200 {
                    push_result(&queue, &ctx, extract_json_string(&resp, "jwt"), None);
                } else {
                    let error = extract_json_string(&resp, "error")
                        .unwrap_or_else(|| format!("Signup failed ({})", status));
                    push_result(&queue, &ctx, None, Some(error));
                }
            }
            Err(e) => {
                push_result(&queue, &ctx, None, Some(format!("Network error: {}", e)));
            }
        }
    });
}

/// Fire login request asynchronously.
pub(crate) fn api_login(
    email: String,
    password: String,
    queue: Arc<Mutex<Vec<WebIoMessage>>>,
    ctx: Option<egui::Context>,
) {
    wasm_bindgen_futures::spawn_local(async move {
        let body = format!(
            r#"{{"email":"{}","password":"{}"}}"#,
            json_escape(&email),
            json_escape(&password),
        );
        match post_json("/api/auth/login", &body).await {
            Ok((status, resp)) => {
                if status == 200 {
                    push_result(&queue, &ctx, extract_json_string(&resp, "jwt"), None);
                } else {
                    let error = extract_json_string(&resp, "error")
                        .unwrap_or_else(|| format!("Login failed ({})", status));
                    push_result(&queue, &ctx, None, Some(error));
                }
            }
            Err(e) => {
                push_result(&queue, &ctx, None, Some(format!("Network error: {}", e)));
            }
        }
    });
}

/// GET with Bearer auth header.
async fn get_authed(url: &str, jwt: &str) -> Result<(u16, String), String> {
    let opts = RequestInit::new();
    opts.set_method("GET");

    let headers = Headers::new().map_err(|e| format!("{:?}", e))?;
    headers
        .set("Authorization", &format!("Bearer {}", jwt))
        .map_err(|e| format!("{:?}", e))?;
    opts.set_headers(&headers);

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

    let body_str = text.as_string().unwrap_or_default();
    Ok((status, body_str))
}

/// Fire redeem request asynchronously (requires existing JWT).
pub(crate) fn api_redeem(
    code: String,
    jwt: String,
    queue: Arc<Mutex<Vec<WebIoMessage>>>,
    ctx: Option<egui::Context>,
) {
    wasm_bindgen_futures::spawn_local(async move {
        let body = format!(
            r#"{{"code":"{}"}}"#,
            json_escape(&code),
        );
        match post_json_authed("/api/auth/redeem", &body, &jwt).await {
            Ok((status, resp)) => {
                if status == 200 {
                    push_result(&queue, &ctx, extract_json_string(&resp, "jwt"), None);
                } else {
                    let error = extract_json_string(&resp, "error")
                        .unwrap_or_else(|| format!("Redeem failed ({})", status));
                    push_result(&queue, &ctx, None, Some(error));
                }
            }
            Err(e) => {
                push_result(&queue, &ctx, None, Some(format!("Network error: {}", e)));
            }
        }
    });
}

/// Fire checkout request — creates Stripe Checkout Session and returns URL.
pub(crate) fn api_checkout(
    jwt: String,
    queue: Arc<Mutex<Vec<WebIoMessage>>>,
    ctx: Option<egui::Context>,
) {
    wasm_bindgen_futures::spawn_local(async move {
        match post_json_authed("/api/payments/checkout", "{}", &jwt).await {
            Ok((status, resp)) => {
                if status == 200 {
                    if let Some(url) = extract_json_string(&resp, "url") {
                        queue.lock().unwrap().push(WebIoMessage::CheckoutUrl(url));
                    } else {
                        queue.lock().unwrap().push(WebIoMessage::CheckoutError(
                            "No checkout URL returned".to_string(),
                        ));
                    }
                } else {
                    let error = extract_json_string(&resp, "error")
                        .unwrap_or_else(|| format!("Checkout failed ({})", status));
                    queue.lock().unwrap().push(WebIoMessage::CheckoutError(error));
                }
            }
            Err(e) => {
                queue.lock().unwrap().push(WebIoMessage::CheckoutError(
                    format!("Network error: {}", e),
                ));
            }
        }
        if let Some(ctx) = &ctx {
            ctx.request_repaint();
        }
    });
}

/// Refresh session by calling /api/auth/me — used after payment return.
pub(crate) fn api_me(
    jwt: String,
    queue: Arc<Mutex<Vec<WebIoMessage>>>,
    ctx: Option<egui::Context>,
) {
    wasm_bindgen_futures::spawn_local(async move {
        match get_authed("/api/auth/me", &jwt).await {
            Ok((status, resp)) => {
                if status == 200 {
                    let tier = extract_json_string(&resp, "tier");
                    queue.lock().unwrap().push(WebIoMessage::MeResult { tier });
                }
            }
            Err(_) => {}
        }
        if let Some(ctx) = &ctx {
            ctx.request_repaint();
        }
    });
}

/// Fire forgot-password request asynchronously.
pub(crate) fn api_forgot_password(
    email: String,
    queue: Arc<Mutex<Vec<WebIoMessage>>>,
    ctx: Option<egui::Context>,
) {
    wasm_bindgen_futures::spawn_local(async move {
        let body = format!(
            r#"{{"email":"{}"}}"#,
            json_escape(&email),
        );
        match post_json("/api/auth/forgot-password", &body).await {
            Ok((status, resp)) => {
                if status == 200 {
                    queue.lock().unwrap().push(WebIoMessage::ForgotPasswordResult {
                        ok: true,
                        error: None,
                    });
                } else {
                    let error = extract_json_string(&resp, "error")
                        .unwrap_or_else(|| format!("Request failed ({})", status));
                    queue.lock().unwrap().push(WebIoMessage::ForgotPasswordResult {
                        ok: false,
                        error: Some(error),
                    });
                }
            }
            Err(e) => {
                queue.lock().unwrap().push(WebIoMessage::ForgotPasswordResult {
                    ok: false,
                    error: Some(format!("Network error: {}", e)),
                });
            }
        }
        if let Some(ctx) = &ctx {
            ctx.request_repaint();
        }
    });
}

/// Simple GET request (no auth).
async fn get_json(url: &str) -> Result<(u16, String), String> {
    let opts = RequestInit::new();
    opts.set_method("GET");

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

    let body_str = text.as_string().unwrap_or_default();
    Ok((status, body_str))
}

/// Fire Google OAuth login flow — opens popup, polls for JWT.
pub(crate) fn api_google_login(
    queue: Arc<Mutex<Vec<WebIoMessage>>>,
    ctx: Option<egui::Context>,
) {
    wasm_bindgen_futures::spawn_local(async move {
        // 1. Fetch the Google client ID from our backend
        let client_id = match get_json("/api/auth/google-client-id").await {
            Ok((200, resp)) => match extract_json_string(&resp, "client_id") {
                Some(id) => id,
                None => {
                    push_result(&queue, &ctx, None, Some("Failed to get Google client ID".to_string()));
                    return;
                }
            },
            _ => {
                push_result(&queue, &ctx, None, Some("Failed to get Google client ID".to_string()));
                return;
            }
        };

        // 2. Build the Google OAuth consent URL
        let window = match web_sys::window() {
            Some(w) => w,
            None => {
                push_result(&queue, &ctx, None, Some("No window".to_string()));
                return;
            }
        };

        let origin = window.location().origin().unwrap_or_default();
        let redirect_uri = format!("{}/auth_callback.html", origin);

        let auth_url = format!(
            "https://accounts.google.com/o/oauth2/v2/auth?client_id={}&redirect_uri={}&response_type=code&scope=openid%20email%20profile&prompt=select_account",
            js_sys::encode_uri_component(&client_id),
            js_sys::encode_uri_component(&redirect_uri),
        );

        // 3. Open popup
        let popup = match window.open_with_url_and_target_and_features(
            &auth_url,
            "_blank",
            "width=600,height=700,popup=yes",
        ) {
            Ok(Some(p)) => p,
            _ => {
                push_result(&queue, &ctx, None, Some("Popup blocked \u{2014} please allow popups for this site".to_string()));
                return;
            }
        };

        // 4. Listen for postMessage from the callback page (works cross-origin).
        //    Store received JWT in a shared cell, poll for it + popup closed.
        let jwt_cell = std::rc::Rc::new(std::cell::RefCell::new(None::<String>));
        let jwt_cell_clone = jwt_cell.clone();

        let listener = wasm_bindgen::closure::Closure::<dyn FnMut(JsValue)>::new(move |event: JsValue| {
            let data = js_sys::Reflect::get(&event, &"data".into()).unwrap_or(JsValue::NULL);
            let msg_type = js_sys::Reflect::get(&data, &"type".into()).ok()
                .and_then(|v| v.as_string());
            if msg_type.as_deref() == Some("yosprite-google-auth") {
                if let Some(jwt) = js_sys::Reflect::get(&data, &"jwt".into()).ok()
                    .and_then(|v| v.as_string()) {
                    *jwt_cell_clone.borrow_mut() = Some(jwt);
                }
            }
        });
        let _ = window.add_event_listener_with_callback(
            "message",
            listener.as_ref().unchecked_ref(),
        );

        let result: Result<String, String> = async {
            loop {
                // Wait 500ms
                let promise = js_sys::Promise::new(&mut |resolve, _| {
                    let _ = window.set_timeout_with_callback_and_timeout_and_arguments_0(
                        &resolve, 500,
                    );
                });
                JsFuture::from(promise).await.map_err(|e| format!("{:?}", e))?;

                // Check if JWT arrived via postMessage
                if let Some(jwt) = jwt_cell.borrow().clone() {
                    let _ = popup.close();
                    return Ok(jwt);
                }

                // Check if popup was closed by user
                let closed = js_sys::Reflect::get(&popup, &"closed".into())
                    .map_err(|e| format!("{:?}", e))?
                    .as_bool()
                    .unwrap_or(true);

                if closed {
                    return Err("Google sign-in cancelled".to_string());
                }
            }
        }.await;

        // Clean up listener
        let _ = window.remove_event_listener_with_callback(
            "message",
            listener.as_ref().unchecked_ref(),
        );
        drop(listener);

        match result {
            Ok(jwt) => {
                queue.lock().unwrap().push(WebIoMessage::GoogleAuthResult {
                    jwt: Some(jwt),
                    error: None,
                });
            }
            Err(e) => {
                queue.lock().unwrap().push(WebIoMessage::GoogleAuthResult {
                    jwt: None,
                    error: Some(e),
                });
            }
        }
        if let Some(ctx) = &ctx {
            ctx.request_repaint();
        }
    });
}
