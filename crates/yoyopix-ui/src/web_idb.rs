//! IndexedDB wrapper for session recovery and recent files persistence (WASM only).

use std::cell::RefCell;
use wasm_bindgen::prelude::*;
use wasm_bindgen::JsCast;
use wasm_bindgen_futures::JsFuture;
use js_sys::{Array, Object, Reflect, Uint8Array};
use web_sys::{IdbDatabase, IdbRequest, IdbTransactionMode};

use crate::panels::home::RecentFileMeta;

const DB_NAME: &str = "yosprite_db";
const DB_VERSION: u32 = 1;
const SESSION_STORE: &str = "session";
const RECENT_STORE: &str = "recent_files";

// ──────────────────────────── DB Cache ────────────────────────────

thread_local! {
    /// Cached IDB database connection (avoids reopening on every operation).
    static CACHED_DB: RefCell<Option<IdbDatabase>> = RefCell::new(None);
    /// Latest serialized session JS object (for beforeunload fire-and-forget save).
    static LATEST_SESSION_JS: RefCell<Option<JsValue>> = RefCell::new(None);
}

/// A single document entry in a saved session.
#[derive(Clone)]
pub struct SessionDocEntry {
    pub name: String,
    pub yoyo_bytes: Vec<u8>,
}

// ──────────────────────────── Helpers ────────────────────────────

/// Await an IdbRequest as a Future, returning its result.
async fn await_request(req: &IdbRequest) -> Result<JsValue, String> {
    let promise = js_sys::Promise::new(&mut |resolve, reject| {
        let resolve2 = resolve.clone();
        let reject2 = reject.clone();

        let onsuccess = Closure::once(move |event: web_sys::Event| {
            let target = event.target().unwrap();
            let req: IdbRequest = target.unchecked_into();
            let _ = resolve2.call1(&JsValue::NULL, &req.result().unwrap_or(JsValue::NULL));
        });
        let onerror = Closure::once(move |_event: web_sys::Event| {
            let _ = reject2.call1(&JsValue::NULL, &"IDB request failed".into());
        });

        req.set_onsuccess(Some(onsuccess.as_ref().unchecked_ref()));
        req.set_onerror(Some(onerror.as_ref().unchecked_ref()));
        onsuccess.forget();
        onerror.forget();
    });
    JsFuture::from(promise).await.map_err(|e| format!("{:?}", e))
}

/// Wait for an IDB transaction to complete.
async fn await_tx(tx: &web_sys::IdbTransaction) -> Result<(), String> {
    let promise = js_sys::Promise::new(&mut |resolve, reject| {
        let resolve2 = resolve.clone();
        let reject2 = reject.clone();

        let oncomplete = Closure::once(move |_event: web_sys::Event| {
            let _ = resolve2.call0(&JsValue::NULL);
        });
        let onerror = Closure::once(move |_event: web_sys::Event| {
            let _ = reject2.call1(&JsValue::NULL, &"IDB transaction failed".into());
        });

        tx.set_oncomplete(Some(oncomplete.as_ref().unchecked_ref()));
        tx.set_onerror(Some(onerror.as_ref().unchecked_ref()));
        oncomplete.forget();
        onerror.forget();
    });
    JsFuture::from(promise).await.map_err(|e| format!("{:?}", e))?;
    Ok(())
}

// ──────────────────────────── Database Open ────────────────────────────

/// Open (or create) the IndexedDB database, using a cached connection when available.
async fn open_db() -> Result<IdbDatabase, String> {
    // Return cached DB if available
    let cached = CACHED_DB.with(|c| c.borrow().clone());
    if let Some(db) = cached {
        return Ok(db);
    }

    let window = web_sys::window().ok_or("no window")?;
    let idb_factory = window
        .indexed_db()
        .map_err(|e| format!("{:?}", e))?
        .ok_or("IndexedDB not available")?;

    let open_req = idb_factory
        .open_with_u32(DB_NAME, DB_VERSION)
        .map_err(|e| format!("{:?}", e))?;

    // Handle upgradeneeded to create object stores
    let on_upgrade = Closure::once(move |event: web_sys::Event| {
        let target = event.target().unwrap();
        let req: IdbRequest = target.unchecked_into();
        let db: IdbDatabase = req.result().unwrap().unchecked_into();

        // Session store — single key "current"
        let _ = db.create_object_store(SESSION_STORE);

        // Recent files store — auto-increment key with timestamp index
        let params = web_sys::IdbObjectStoreParameters::new();
        params.set_auto_increment(true);
        if let Ok(store) =
            db.create_object_store_with_optional_parameters(RECENT_STORE, &params)
        {
            let idx_params = web_sys::IdbIndexParameters::new();
            idx_params.set_unique(false);
            let _ = store.create_index_with_str_and_optional_parameters(
                "timestamp",
                "timestamp",
                &idx_params,
            );
        }
    });
    open_req.set_onupgradeneeded(Some(on_upgrade.as_ref().unchecked_ref()));

    let db = await_request(&open_req).await?;
    on_upgrade.forget();

    let db: IdbDatabase = db.dyn_into::<IdbDatabase>()
        .map_err(|_| "result is not IdbDatabase".to_string())?;

    // Cache for future use
    CACHED_DB.with(|c| *c.borrow_mut() = Some(db.clone()));
    log::info!("IDB database opened and cached");

    Ok(db)
}

// ──────────────────────────── Session Recovery ────────────────────────────

/// Check whether a saved session exists (fast check, no data loaded).
pub async fn has_session() -> Result<bool, String> {
    let db = open_db().await?;
    let tx = db
        .transaction_with_str_and_mode(SESSION_STORE, IdbTransactionMode::Readonly)
        .map_err(|e| format!("{:?}", e))?;
    let store = tx.object_store(SESSION_STORE).map_err(|e| format!("{:?}", e))?;
    let req = store.get(&"current".into()).map_err(|e| format!("{:?}", e))?;
    let result = await_request(&req).await?;
    let exists = !result.is_undefined() && !result.is_null();
    log::info!("Session check: exists={}", exists);
    Ok(exists)
}

/// Safely copy a Rust byte slice into a new JS-owned Uint8Array.
/// Uses explicit new + copy_from to guarantee the data is on the JS heap,
/// independent of WASM linear memory.
fn bytes_to_uint8array(data: &[u8]) -> Uint8Array {
    let arr = Uint8Array::new_with_length(data.len() as u32);
    arr.copy_from(data);
    arr
}

/// Build a JS session object from entries (without writing to IDB).
pub fn build_session_js(entries: &[SessionDocEntry]) -> Result<JsValue, String> {
    let session_obj = Object::new();
    let docs_array = Array::new();
    for (i, entry) in entries.iter().enumerate() {
        let doc_obj = Object::new();
        Reflect::set(&doc_obj, &"name".into(), &entry.name.clone().into())
            .map_err(|e| format!("{:?}", e))?;
        let src_len = entry.yoyo_bytes.len();
        let bytes = bytes_to_uint8array(&entry.yoyo_bytes);
        let js_len = bytes.length();
        log::info!(
            "build_session_js: doc[{}] '{}' src={} bytes, js_uint8={} bytes",
            i, entry.name, src_len, js_len
        );
        Reflect::set(&doc_obj, &"yoyo_bytes".into(), &bytes)
            .map_err(|e| format!("{:?}", e))?;
        docs_array.push(&doc_obj);
    }
    Reflect::set(&session_obj, &"documents".into(), &docs_array)
        .map_err(|e| format!("{:?}", e))?;
    Reflect::set(
        &session_obj,
        &"saved_at".into(),
        &js_sys::Date::now().into(),
    )
    .map_err(|e| format!("{:?}", e))?;
    Ok(session_obj.into())
}

/// Cache a session JS object for the beforeunload handler.
pub fn cache_session_for_unload(session_js: &JsValue) {
    LATEST_SESSION_JS.with(|c| *c.borrow_mut() = Some(session_js.clone()));
}

/// Save all open documents as a session snapshot.
pub async fn save_session(entries: Vec<SessionDocEntry>) -> Result<(), String> {
    let session_obj = build_session_js(&entries)?;

    // Also cache for beforeunload
    cache_session_for_unload(&session_obj);

    let db = open_db().await?;
    let tx = db
        .transaction_with_str_and_mode(SESSION_STORE, IdbTransactionMode::Readwrite)
        .map_err(|e| format!("{:?}", e))?;
    let store = tx.object_store(SESSION_STORE).map_err(|e| format!("{:?}", e))?;

    let req = store
        .put_with_key(&session_obj, &"current".into())
        .map_err(|e| format!("{:?}", e))?;
    await_request(&req).await?;
    await_tx(&tx).await?;
    log::info!("Session auto-saved to IDB ({} docs)", entries.len());
    Ok(())
}

/// Load the saved session (all documents with their bytes).
pub async fn load_session() -> Result<Option<Vec<SessionDocEntry>>, String> {
    let db = open_db().await?;
    let tx = db
        .transaction_with_str_and_mode(SESSION_STORE, IdbTransactionMode::Readonly)
        .map_err(|e| format!("{:?}", e))?;
    let store = tx.object_store(SESSION_STORE).map_err(|e| format!("{:?}", e))?;
    let req = store.get(&"current".into()).map_err(|e| format!("{:?}", e))?;
    let result = await_request(&req).await?;

    if result.is_undefined() || result.is_null() {
        return Ok(None);
    }

    let docs_val =
        Reflect::get(&result, &"documents".into()).map_err(|e| format!("{:?}", e))?;
    let docs_array: Array = docs_val
        .dyn_into()
        .map_err(|_| "documents is not an array")?;

    let mut entries = Vec::new();
    log::info!("load_session: found {} documents", docs_array.length());
    for i in 0..docs_array.length() {
        let doc_obj = docs_array.get(i);
        let name = Reflect::get(&doc_obj, &"name".into())
            .ok()
            .and_then(|v| v.as_string())
            .unwrap_or_else(|| format!("Recovered {}", i + 1));
        let bytes_val =
            Reflect::get(&doc_obj, &"yoyo_bytes".into()).map_err(|e| format!("{:?}", e))?;

        // Handle both Uint8Array and ArrayBuffer (IDB may return either)
        let yoyo_bytes = if bytes_val.is_instance_of::<Uint8Array>() {
            let uint8: Uint8Array = bytes_val.unchecked_into();
            uint8.to_vec()
        } else if bytes_val.is_instance_of::<js_sys::ArrayBuffer>() {
            log::info!("  doc[{}] '{}': yoyo_bytes is ArrayBuffer, wrapping", i, name);
            let buf: js_sys::ArrayBuffer = bytes_val.unchecked_into();
            let uint8 = Uint8Array::new(&buf);
            uint8.to_vec()
        } else {
            let js_type = bytes_val.js_typeof();
            let js_type_str = js_type.as_string().unwrap_or_else(|| "??".into());
            log::error!("  doc[{}] '{}': yoyo_bytes has unexpected type '{}'", i, name, js_type_str);
            continue; // skip this entry instead of crashing
        };

        log::info!("  doc[{}] '{}': loaded {} bytes", i, name, yoyo_bytes.len());

        if yoyo_bytes.len() < 8 {
            log::error!("  doc[{}] '{}': too few bytes ({}) — skipping", i, name, yoyo_bytes.len());
            continue;
        }

        entries.push(SessionDocEntry {
            name,
            yoyo_bytes,
        });
    }
    Ok(Some(entries))
}

/// Clear the saved session data.
pub async fn clear_session() -> Result<(), String> {
    let db = open_db().await?;
    let tx = db
        .transaction_with_str_and_mode(SESSION_STORE, IdbTransactionMode::Readwrite)
        .map_err(|e| format!("{:?}", e))?;
    let store = tx.object_store(SESSION_STORE).map_err(|e| format!("{:?}", e))?;
    let req = store.delete(&"current".into()).map_err(|e| format!("{:?}", e))?;
    await_request(&req).await?;
    await_tx(&tx).await?;
    Ok(())
}

// ──────────────────────────── Unload Handler ────────────────────────────

/// Synchronous fire-and-forget session save using the cached DB.
/// Used by the beforeunload handler — does NOT await, just starts the IDB write
/// and lets the browser complete the transaction during page unload.
fn save_session_fire_and_forget() {
    LATEST_SESSION_JS.with(|sjs| {
        let session = sjs.borrow();
        let session = match session.as_ref() {
            Some(s) => s,
            None => return,
        };
        CACHED_DB.with(|cdb| {
            let db = cdb.borrow();
            let db = match db.as_ref() {
                Some(d) => d,
                None => return,
            };
            let tx = db.transaction_with_str_and_mode(SESSION_STORE, IdbTransactionMode::Readwrite).ok();
            if let Some(tx) = tx {
                if let Ok(store) = tx.object_store(SESSION_STORE) {
                    let _ = store.put_with_key(session, &"current".into());
                    // Transaction auto-commits — browser keeps it alive during unload.
                }
            }
        });
    });
}

/// Register a `beforeunload` event handler that saves the cached session to IDB.
/// Call once during app startup (after the DB has been opened at least once).
pub fn register_unload_handler() {
    let handler = Closure::wrap(Box::new(move |_: web_sys::Event| {
        save_session_fire_and_forget();
    }) as Box<dyn FnMut(web_sys::Event)>);

    if let Some(window) = web_sys::window() {
        let _ = window.add_event_listener_with_callback(
            "beforeunload",
            handler.as_ref().unchecked_ref(),
        );
        // Also save when the page becomes hidden (tab switch, minimize, mobile app switch)
        let _ = window.add_event_listener_with_callback(
            "visibilitychange",
            handler.as_ref().unchecked_ref(),
        );
    }
    handler.forget();
    log::info!("Registered beforeunload + visibilitychange session save handlers");
}

// ──────────────────────────── Recent Files ────────────────────────────

/// Add a file to the recent files store.
pub async fn add_recent_file(name: String, yoyo_bytes: Vec<u8>) -> Result<(), String> {
    log::info!("add_recent_file: '{}' with {} bytes", name, yoyo_bytes.len());
    let db = open_db().await?;
    let tx = db
        .transaction_with_str_and_mode(RECENT_STORE, IdbTransactionMode::Readwrite)
        .map_err(|e| format!("{:?}", e))?;
    let store = tx.object_store(RECENT_STORE).map_err(|e| format!("{:?}", e))?;

    let obj = Object::new();
    Reflect::set(&obj, &"name".into(), &name.into()).map_err(|e| format!("{:?}", e))?;
    let size = yoyo_bytes.len() as u32;
    let bytes = bytes_to_uint8array(&yoyo_bytes);
    log::info!("add_recent_file: Uint8Array length = {}", bytes.length());
    Reflect::set(&obj, &"yoyo_bytes".into(), &bytes).map_err(|e| format!("{:?}", e))?;
    Reflect::set(&obj, &"timestamp".into(), &js_sys::Date::now().into())
        .map_err(|e| format!("{:?}", e))?;
    Reflect::set(&obj, &"size_bytes".into(), &(size).into())
        .map_err(|e| format!("{:?}", e))?;

    let req = store.add(&obj).map_err(|e| format!("{:?}", e))?;
    await_request(&req).await?;
    await_tx(&tx).await?;

    // Prune old entries (keep last 20)
    prune_recent_files(&db, 20).await?;

    Ok(())
}

/// Load recent file metadata (no yoyo_bytes), ordered by timestamp descending.
pub async fn load_recent_files_meta(limit: usize) -> Result<Vec<RecentFileMeta>, String> {
    let db = open_db().await?;
    let tx = db
        .transaction_with_str_and_mode(RECENT_STORE, IdbTransactionMode::Readonly)
        .map_err(|e| format!("{:?}", e))?;
    let store = tx.object_store(RECENT_STORE).map_err(|e| format!("{:?}", e))?;
    let index = store
        .index("timestamp")
        .map_err(|e| format!("{:?}", e))?;

    // Open a cursor in "prev" direction (newest first)
    let req = index
        .open_cursor_with_range_and_direction(
            &JsValue::NULL,
            web_sys::IdbCursorDirection::Prev,
        )
        .map_err(|e| format!("{:?}", e))?;

    let entries = cursor_collect_meta(&req, limit).await?;
    log::info!("Loaded {} recent file entries from IDB", entries.len());
    Ok(entries)
}

/// Load the full yoyo_bytes for a specific recent file by its IDB key.
pub async fn load_recent_file_bytes(id: u32) -> Result<(String, Vec<u8>), String> {
    let db = open_db().await?;
    let tx = db
        .transaction_with_str_and_mode(RECENT_STORE, IdbTransactionMode::Readonly)
        .map_err(|e| format!("{:?}", e))?;
    let store = tx.object_store(RECENT_STORE).map_err(|e| format!("{:?}", e))?;
    let req = store
        .get(&(id as f64).into())
        .map_err(|e| format!("{:?}", e))?;
    let result = await_request(&req).await?;

    if result.is_undefined() || result.is_null() {
        log::error!("Recent file not found for IDB key {}", id);
        return Err(format!("Recent file not found (id={})", id));
    }

    let name = Reflect::get(&result, &"name".into())
        .ok()
        .and_then(|v| v.as_string())
        .unwrap_or_else(|| "Unknown".into());
    let bytes_val =
        Reflect::get(&result, &"yoyo_bytes".into()).map_err(|e| format!("{:?}", e))?;

    // Check the JS type of yoyo_bytes before casting
    let js_type = bytes_val.js_typeof();
    let js_type_str = js_type.as_string().unwrap_or_else(|| "??".into());
    let is_uint8 = bytes_val.is_instance_of::<Uint8Array>();
    log::info!(
        "load_recent_file_bytes: id={}, name='{}', yoyo_bytes JS type='{}', instanceof Uint8Array={}",
        id, name, js_type_str, is_uint8
    );

    if !is_uint8 {
        // Try ArrayBuffer fallback
        if bytes_val.is_instance_of::<js_sys::ArrayBuffer>() {
            log::info!("  → yoyo_bytes is ArrayBuffer, wrapping in Uint8Array");
            let buf: js_sys::ArrayBuffer = bytes_val.unchecked_into();
            let uint8 = Uint8Array::new(&buf);
            let vec = uint8.to_vec();
            log::info!("  → loaded {} bytes from ArrayBuffer", vec.len());
            return Ok((name, vec));
        }
        return Err(format!("yoyo_bytes is not Uint8Array (type='{}')", js_type_str));
    }

    let uint8: Uint8Array = bytes_val.unchecked_into();
    let vec = uint8.to_vec();
    log::info!("load_recent_file_bytes: loaded {} bytes for '{}'", vec.len(), name);
    Ok((name, vec))
}

/// Collect metadata from an IDB cursor request (no yoyo_bytes).
async fn cursor_collect_meta(
    req: &IdbRequest,
    limit: usize,
) -> Result<Vec<RecentFileMeta>, String> {
    let entries = std::sync::Arc::new(std::sync::Mutex::new(Vec::<RecentFileMeta>::new()));
    let entries_clone = entries.clone();

    let promise = js_sys::Promise::new(&mut |resolve, reject| {
        let entries = entries_clone.clone();
        let resolve = resolve.clone();
        let reject_for_cb = reject.clone();
        let reject_for_err = reject.clone();

        let cb = Closure::wrap(Box::new(move |event: web_sys::Event| {
            let target = event.target().unwrap();
            let req: IdbRequest = target.unchecked_into();
            let result = match req.result() {
                Ok(v) => v,
                Err(_) => {
                    let _ = reject_for_cb.call1(&JsValue::NULL, &"cursor result error".into());
                    return;
                }
            };

            if result.is_null() || result.is_undefined() {
                let _ = resolve.call0(&JsValue::NULL);
                return;
            }

            let cursor: web_sys::IdbCursorWithValue = result.unchecked_into();
            let value = cursor.value().unwrap_or(JsValue::NULL);

            // Get auto-increment id via Reflect (more reliable than cursor.primary_key())
            let cursor_js: &JsValue = cursor.as_ref();
            let id = Reflect::get(cursor_js, &"primaryKey".into())
                .ok()
                .and_then(|k| k.as_f64())
                .unwrap_or(0.0) as u32;
            let name = Reflect::get(&value, &"name".into())
                .ok()
                .and_then(|v| v.as_string())
                .unwrap_or_else(|| "???".into());
            let timestamp_ms = Reflect::get(&value, &"timestamp".into())
                .ok()
                .and_then(|v| v.as_f64())
                .unwrap_or(0.0);
            let size_bytes = Reflect::get(&value, &"size_bytes".into())
                .ok()
                .and_then(|v| v.as_f64())
                .unwrap_or(0.0) as u32;

            let mut list = entries.lock().unwrap();
            list.push(RecentFileMeta {
                id,
                name,
                timestamp_ms,
                size_bytes,
            });

            if list.len() >= limit {
                let _ = resolve.call0(&JsValue::NULL);
                return;
            }
            drop(list);

            let _ = cursor.continue_().ok();
        }) as Box<dyn FnMut(web_sys::Event)>);

        req.set_onsuccess(Some(cb.as_ref().unchecked_ref()));
        cb.forget();

        let onerror = Closure::once(move |_event: web_sys::Event| {
            let _ = reject_for_err.call1(&JsValue::NULL, &"cursor error".into());
        });
        req.set_onerror(Some(onerror.as_ref().unchecked_ref()));
        onerror.forget();
    });

    JsFuture::from(promise)
        .await
        .map_err(|e| format!("{:?}", e))?;

    let result = entries.lock().unwrap().clone();
    Ok(result)
}

/// Remove old recent file entries, keeping only the `keep` most recent.
async fn prune_recent_files(db: &IdbDatabase, keep: usize) -> Result<(), String> {
    let tx = db
        .transaction_with_str_and_mode(RECENT_STORE, IdbTransactionMode::Readwrite)
        .map_err(|e| format!("{:?}", e))?;
    let store = tx.object_store(RECENT_STORE).map_err(|e| format!("{:?}", e))?;

    // Count total entries
    let count_req = store.count().map_err(|e| format!("{:?}", e))?;
    let count_val = await_request(&count_req).await?;
    let total = count_val.as_f64().unwrap_or(0.0) as usize;

    if total <= keep {
        return Ok(());
    }

    let to_delete = total - keep;

    // Open cursor in forward (oldest first) direction on the timestamp index
    let index = store
        .index("timestamp")
        .map_err(|e| format!("{:?}", e))?;
    let cursor_req = index
        .open_cursor_with_range_and_direction(
            &JsValue::NULL,
            web_sys::IdbCursorDirection::Next,
        )
        .map_err(|e| format!("{:?}", e))?;

    let deleted = std::sync::Arc::new(std::sync::Mutex::new(0usize));
    let deleted_clone = deleted.clone();

    let promise = js_sys::Promise::new(&mut |resolve, reject| {
        let deleted = deleted_clone.clone();
        let resolve = resolve.clone();
        let reject_for_cb = reject.clone();
        let reject_for_err = reject.clone();

        let cb = Closure::wrap(Box::new(move |event: web_sys::Event| {
            let target = event.target().unwrap();
            let req: IdbRequest = target.unchecked_into();
            let result = match req.result() {
                Ok(v) => v,
                Err(_) => {
                    let _ = reject_for_cb.call1(&JsValue::NULL, &"prune cursor error".into());
                    return;
                }
            };

            if result.is_null() || result.is_undefined() {
                let _ = resolve.call0(&JsValue::NULL);
                return;
            }

            let mut count = deleted.lock().unwrap();
            if *count >= to_delete {
                let _ = resolve.call0(&JsValue::NULL);
                return;
            }

            let cursor: web_sys::IdbCursorWithValue = result.unchecked_into();
            let _ = cursor.delete().ok();
            *count += 1;

            if *count >= to_delete {
                let _ = resolve.call0(&JsValue::NULL);
                return;
            }
            drop(count);

            let _ = cursor.continue_().ok();
        }) as Box<dyn FnMut(web_sys::Event)>);

        cursor_req.set_onsuccess(Some(cb.as_ref().unchecked_ref()));
        cb.forget();

        let onerror = Closure::once(move |_event: web_sys::Event| {
            let _ = reject_for_err.call1(&JsValue::NULL, &"prune error".into());
        });
        cursor_req.set_onerror(Some(onerror.as_ref().unchecked_ref()));
        onerror.forget();
    });

    JsFuture::from(promise)
        .await
        .map_err(|e| format!("{:?}", e))?;
    await_tx(&tx).await?;
    Ok(())
}

/// Clear all recent files from IDB.
pub async fn clear_recent_files() -> Result<(), String> {
    let db = open_db().await?;
    let tx = db
        .transaction_with_str_and_mode(RECENT_STORE, IdbTransactionMode::Readwrite)
        .map_err(|e| format!("{:?}", e))?;
    let store = tx.object_store(RECENT_STORE).map_err(|e| format!("{:?}", e))?;
    let req = store.clear().map_err(|e| format!("{:?}", e))?;
    await_request(&req).await?;
    await_tx(&tx).await?;
    Ok(())
}

/// Migrate IDB data when the .yoyo format changes. Uses a localStorage flag
/// to track the last-known format version. If stale data from an older format
/// is detected, purge all session and recent files (they can't be parsed).
pub async fn maybe_migrate_idb() -> Result<(), String> {
    const KEY: &str = "yosprite_yoyo_version";
    const CURRENT: &str = "3";

    let stored = web_sys::window()
        .and_then(|w| w.local_storage().ok().flatten())
        .and_then(|ls| ls.get_item(KEY).ok().flatten())
        .unwrap_or_default();
    if stored == CURRENT {
        return Ok(()); // already migrated
    }

    log::info!("IDB migration: yoyo format changed (stored='{}', current='{}'), purging stale data", stored, CURRENT);
    // Clear both stores
    let _ = clear_session().await;
    let _ = clear_recent_files().await;

    if let Some(ls) = web_sys::window()
        .and_then(|w| w.local_storage().ok().flatten())
    {
        let _ = ls.set_item(KEY, CURRENT);
    }
    log::info!("IDB migration complete — stale session and recent files cleared");
    Ok(())
}
