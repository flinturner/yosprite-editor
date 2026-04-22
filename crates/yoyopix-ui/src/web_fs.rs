//! File System Access API interop for WASM.
//!
//! Uses `showSaveFilePicker` / `showOpenFilePicker` to let the user
//! choose files from a native OS dialog in the browser.
//! Falls back to `<input type="file">` and Blob downloads on Firefox/Safari.

use wasm_bindgen::prelude::*;
use wasm_bindgen::JsCast;
use wasm_bindgen_futures::JsFuture;
use js_sys::{Object, Array, Reflect, Uint8Array};

// ─── Feature detection ───────────────────────────────────────────────

/// Returns `true` if the File System Access API is available (Chromium browsers).
fn has_file_system_access() -> bool {
    web_sys::window()
        .and_then(|w| Reflect::get(&w, &"showOpenFilePicker".into()).ok())
        .and_then(|v| v.dyn_ref::<js_sys::Function>().map(|_| true))
        .unwrap_or(false)
}

// ─── Fallback: open via <input type="file"> ──────────────────────────

/// Opens a hidden `<input type="file">`, waits for the user to pick a file,
/// reads its contents, and returns `(bytes, filename)`.
async fn fallback_open_file(accept: &str) -> Result<(Vec<u8>, String), String> {
    let window = web_sys::window().ok_or("no window")?;
    let doc = window.document().ok_or("no document")?;

    let input: web_sys::HtmlInputElement = doc
        .create_element("input")
        .map_err(|e| format!("{:?}", e))?
        .dyn_into()
        .map_err(|_| "not an HtmlInputElement")?;

    input.set_type("file");
    input.set_attribute("accept", accept).map_err(|e| format!("{:?}", e))?;
    input.style().set_property("display", "none").map_err(|e| format!("{:?}", e))?;

    doc.body()
        .ok_or("no body")?
        .append_child(&input)
        .map_err(|e| format!("{:?}", e))?;

    // Create a promise that resolves on "change" or rejects on "cancel"
    let input_clone = input.clone();
    let promise = js_sys::Promise::new(&mut |resolve, reject| {
        // change → user picked a file
        let resolve2 = resolve.clone();
        let change_cb = Closure::once_into_js(move |_event: web_sys::Event| {
            resolve2.call0(&JsValue::NULL).ok();
        });
        input_clone
            .add_event_listener_with_callback("change", change_cb.unchecked_ref())
            .ok();

        // cancel → user closed the dialog without picking
        let cancel_cb = Closure::once_into_js(move |_event: web_sys::Event| {
            let err = JsValue::from_str("AbortError: user cancelled file picker");
            reject.call1(&JsValue::NULL, &err).ok();
        });
        input_clone
            .add_event_listener_with_callback("cancel", cancel_cb.unchecked_ref())
            .ok();
    });

    // Programmatically open the file dialog
    input.click();

    // Wait for user selection or cancellation
    let result = JsFuture::from(promise).await;

    // Clean up DOM element
    if let Some(parent) = input.parent_node() {
        parent.remove_child(&input).ok();
    }

    // Handle cancellation
    result.map_err(|e| {
        e.as_string().unwrap_or_else(|| "AbortError: user cancelled".to_string())
    })?;

    // Read the selected file
    let files: web_sys::FileList = input.files().ok_or("no files selected")?;
    let file: web_sys::File = files.get(0).ok_or("no file at index 0")?;
    let file_name = file.name();

    let ab_promise = file.array_buffer();
    let array_buffer = JsFuture::from(ab_promise)
        .await
        .map_err(|e| format!("{:?}", e))?;

    let uint8 = Uint8Array::new(&array_buffer);
    let bytes = uint8.to_vec();

    Ok((bytes, file_name))
}

// ─── Fallback: save via Blob + <a download> ──────────────────────────

/// Triggers a browser download by creating a Blob and clicking a hidden `<a>` link.
fn fallback_download(filename: &str, data: &[u8]) -> Result<(), String> {
    let window = web_sys::window().ok_or("no window")?;
    let doc = window.document().ok_or("no document")?;

    let uint8 = Uint8Array::from(data);
    let parts = Array::new();
    parts.push(&uint8.buffer());

    let opts = web_sys::BlobPropertyBag::new();
    opts.set_type("application/octet-stream");
    let blob = web_sys::Blob::new_with_buffer_source_sequence_and_options(&parts, &opts)
        .map_err(|e| format!("{:?}", e))?;

    let url = web_sys::Url::create_object_url_with_blob(&blob)
        .map_err(|e| format!("{:?}", e))?;

    let anchor: web_sys::HtmlAnchorElement = doc
        .create_element("a")
        .map_err(|e| format!("{:?}", e))?
        .dyn_into()
        .map_err(|_| "not an HtmlAnchorElement")?;

    anchor.set_href(&url);
    anchor.set_download(filename);
    anchor.style().set_property("display", "none").map_err(|e| format!("{:?}", e))?;

    let body = doc.body().ok_or("no body")?;
    body.append_child(&anchor).map_err(|e| format!("{:?}", e))?;
    anchor.click();
    body.remove_child(&anchor).ok();

    web_sys::Url::revoke_object_url(&url).ok();

    Ok(())
}

// ─── Public API ──────────────────────────────────────────────────────

/// Pick a save location via `showSaveFilePicker`, write `data`, and
/// return the `FileSystemFileHandle` + chosen filename.
pub async fn pick_and_save(
    suggested_name: &str,
    accept_label: &str,
    accept_ext: &str,
    data: &[u8],
) -> Result<(JsValue, String), String> {
    if !has_file_system_access() {
        fallback_download(suggested_name, data)?;
        return Ok((JsValue::NULL, suggested_name.to_string()));
    }

    let window: web_sys::Window = web_sys::window().ok_or("no window")?;

    // Build options: { suggestedName, types: [{ description, accept: { "application/octet-stream": [ext] } }] }
    let options = Object::new();
    Reflect::set(&options, &"suggestedName".into(), &suggested_name.into())
        .map_err(|e| format!("{:?}", e))?;

    let accept_obj = Object::new();
    let exts = Array::new();
    exts.push(&accept_ext.into());
    Reflect::set(&accept_obj, &"application/octet-stream".into(), &exts)
        .map_err(|e| format!("{:?}", e))?;

    let file_type = Object::new();
    Reflect::set(&file_type, &"description".into(), &accept_label.into())
        .map_err(|e| format!("{:?}", e))?;
    Reflect::set(&file_type, &"accept".into(), &accept_obj)
        .map_err(|e| format!("{:?}", e))?;

    let types = Array::new();
    types.push(&file_type);
    Reflect::set(&options, &"types".into(), &types)
        .map_err(|e| format!("{:?}", e))?;

    // Call window.showSaveFilePicker(options)
    let promise = Reflect::apply(
        &Reflect::get(&window, &"showSaveFilePicker".into())
            .map_err(|_| "showSaveFilePicker not available (use Chrome/Edge)")?
            .dyn_into::<js_sys::Function>()
            .map_err(|_| "showSaveFilePicker is not a function")?,
        &window,
        &Array::of1(&options),
    ).map_err(|e| format!("{:?}", e))?;

    let handle = JsFuture::from(js_sys::Promise::from(promise))
        .await
        .map_err(|e| format!("{:?}", e))?;

    // Get the chosen filename from handle.name
    let name_promise = Reflect::get(&handle, &"name".into())
        .map_err(|e| format!("{:?}", e))?;
    let file_name = name_promise.as_string().unwrap_or_else(|| suggested_name.to_string());

    // Write data to the handle
    write_to_handle_inner(&handle, data).await?;

    Ok((handle, file_name))
}

/// Write bytes to an existing `FileSystemFileHandle` (for Save without dialog).
/// If the handle is null (Firefox/Safari fallback), triggers a Blob download instead.
pub async fn write_to_handle(handle: &JsValue, data: &[u8], filename: &str) -> Result<(), String> {
    if handle.is_null() || handle.is_undefined() {
        return fallback_download(filename, data);
    }
    write_to_handle_inner(handle, data).await
}

async fn write_to_handle_inner(handle: &JsValue, data: &[u8]) -> Result<(), String> {
    // const writable = await handle.createWritable();
    let create_writable_fn = Reflect::get(handle, &"createWritable".into())
        .map_err(|e| format!("{:?}", e))?
        .dyn_into::<js_sys::Function>()
        .map_err(|_| "createWritable is not a function")?;
    let writable_promise = create_writable_fn.call0(handle)
        .map_err(|e| format!("{:?}", e))?;
    let writable = JsFuture::from(js_sys::Promise::from(writable_promise))
        .await
        .map_err(|e| format!("{:?}", e))?;

    // await writable.write(data);
    let write_fn = Reflect::get(&writable, &"write".into())
        .map_err(|e| format!("{:?}", e))?
        .dyn_into::<js_sys::Function>()
        .map_err(|_| "write is not a function")?;
    let uint8 = Uint8Array::from(data);
    let write_promise = write_fn.call1(&writable, &uint8)
        .map_err(|e| format!("{:?}", e))?;
    JsFuture::from(js_sys::Promise::from(write_promise))
        .await
        .map_err(|e| format!("{:?}", e))?;

    // await writable.close();
    let close_fn = Reflect::get(&writable, &"close".into())
        .map_err(|e| format!("{:?}", e))?
        .dyn_into::<js_sys::Function>()
        .map_err(|_| "close is not a function")?;
    let close_promise = close_fn.call0(&writable)
        .map_err(|e| format!("{:?}", e))?;
    JsFuture::from(js_sys::Promise::from(close_promise))
        .await
        .map_err(|e| format!("{:?}", e))?;

    Ok(())
}

/// Open `showSaveFilePicker` and return the handle + filename WITHOUT writing data.
/// Used by the Export dialog's browse button to let the user pick a location first.
pub async fn pick_save_handle(
    suggested_name: &str,
    accept_label: &str,
    accept_ext: &str,
) -> Result<(JsValue, String), String> {
    if !has_file_system_access() {
        // No file picker available — just return the suggested name.
        // The actual download happens later via write_to_handle/pick_and_save.
        return Ok((JsValue::NULL, suggested_name.to_string()));
    }

    let window: web_sys::Window = web_sys::window().ok_or("no window")?;

    let options = Object::new();
    Reflect::set(&options, &"suggestedName".into(), &suggested_name.into())
        .map_err(|e| format!("{:?}", e))?;

    let accept_obj = Object::new();
    let exts = Array::new();
    exts.push(&accept_ext.into());
    Reflect::set(&accept_obj, &"application/octet-stream".into(), &exts)
        .map_err(|e| format!("{:?}", e))?;

    let file_type = Object::new();
    Reflect::set(&file_type, &"description".into(), &accept_label.into())
        .map_err(|e| format!("{:?}", e))?;
    Reflect::set(&file_type, &"accept".into(), &accept_obj)
        .map_err(|e| format!("{:?}", e))?;

    let types = Array::new();
    types.push(&file_type);
    Reflect::set(&options, &"types".into(), &types)
        .map_err(|e| format!("{:?}", e))?;

    let promise = Reflect::apply(
        &Reflect::get(&window, &"showSaveFilePicker".into())
            .map_err(|_| "showSaveFilePicker not available (use Chrome/Edge)")?
            .dyn_into::<js_sys::Function>()
            .map_err(|_| "showSaveFilePicker is not a function")?,
        &window,
        &Array::of1(&options),
    ).map_err(|e| format!("{:?}", e))?;

    let handle = JsFuture::from(js_sys::Promise::from(promise))
        .await
        .map_err(|e| format!("{:?}", e))?;

    let name_val = Reflect::get(&handle, &"name".into())
        .map_err(|e| format!("{:?}", e))?;
    let file_name = name_val.as_string().unwrap_or_else(|| suggested_name.to_string());

    Ok((handle, file_name))
}

/// Pick a file via `showOpenFilePicker`, read its contents, and return
/// `(bytes, filename, handle)`.
pub async fn pick_and_open() -> Result<(Vec<u8>, String, JsValue), String> {
    if !has_file_system_access() {
        let (bytes, name) = fallback_open_file(".yoyo,.png,.gif,.ase,.aseprite").await?;
        return Ok((bytes, name, JsValue::NULL));
    }

    let window: web_sys::Window = web_sys::window().ok_or("no window")?;

    // Build options
    let options = Object::new();
    Reflect::set(&options, &"multiple".into(), &JsValue::FALSE)
        .map_err(|e| format!("{:?}", e))?;

    // Accept filter
    let accept_obj = Object::new();
    let exts = Array::new();
    exts.push(&".yoyo".into());
    exts.push(&".png".into());
    exts.push(&".gif".into());
    exts.push(&".ase".into());
    exts.push(&".aseprite".into());
    Reflect::set(&accept_obj, &"application/octet-stream".into(), &exts)
        .map_err(|e| format!("{:?}", e))?;

    let file_type = Object::new();
    Reflect::set(&file_type, &"description".into(), &"Sprite files".into())
        .map_err(|e| format!("{:?}", e))?;
    Reflect::set(&file_type, &"accept".into(), &accept_obj)
        .map_err(|e| format!("{:?}", e))?;

    let types = Array::new();
    types.push(&file_type);
    Reflect::set(&options, &"types".into(), &types)
        .map_err(|e| format!("{:?}", e))?;

    // Call window.showOpenFilePicker(options)
    let promise = Reflect::apply(
        &Reflect::get(&window, &"showOpenFilePicker".into())
            .map_err(|_| "showOpenFilePicker not available (use Chrome/Edge)")?
            .dyn_into::<js_sys::Function>()
            .map_err(|_| "showOpenFilePicker is not a function")?,
        &window,
        &Array::of1(&options),
    ).map_err(|e| format!("{:?}", e))?;

    // Returns an array of FileSystemFileHandle; take the first one
    let handles = JsFuture::from(js_sys::Promise::from(promise))
        .await
        .map_err(|e| format!("{:?}", e))?;
    let handles_arr: Array = handles.dyn_into().map_err(|_| "expected array")?;
    let handle = handles_arr.get(0);

    // Get filename
    let file_name = Reflect::get(&handle, &"name".into())
        .map_err(|e| format!("{:?}", e))?
        .as_string()
        .unwrap_or_else(|| "unknown".to_string());

    // const file = await handle.getFile();
    let get_file_fn = Reflect::get(&handle, &"getFile".into())
        .map_err(|e| format!("{:?}", e))?
        .dyn_into::<js_sys::Function>()
        .map_err(|_| "getFile is not a function")?;
    let file_promise = get_file_fn.call0(&handle)
        .map_err(|e| format!("{:?}", e))?;
    let file = JsFuture::from(js_sys::Promise::from(file_promise))
        .await
        .map_err(|e| format!("{:?}", e))?;

    // const arrayBuffer = await file.arrayBuffer();
    let array_buffer_fn = Reflect::get(&file, &"arrayBuffer".into())
        .map_err(|e| format!("{:?}", e))?
        .dyn_into::<js_sys::Function>()
        .map_err(|_| "arrayBuffer is not a function")?;
    let ab_promise = array_buffer_fn.call0(&file)
        .map_err(|e| format!("{:?}", e))?;
    let array_buffer = JsFuture::from(js_sys::Promise::from(ab_promise))
        .await
        .map_err(|e| format!("{:?}", e))?;

    let uint8 = Uint8Array::new(&array_buffer);
    let bytes = uint8.to_vec();

    Ok((bytes, file_name, handle))
}

/// Pick a directory via `showDirectoryPicker` and return the handle + directory name.
pub async fn pick_directory() -> Result<(JsValue, String), String> {
    if !has_file_system_access() {
        return Err("Directory access requires Chrome or Edge. Use the ZIP export option instead.".to_string());
    }

    let window: web_sys::Window = web_sys::window().ok_or("no window")?;

    let promise = Reflect::apply(
        &Reflect::get(&window, &"showDirectoryPicker".into())
            .map_err(|_| "showDirectoryPicker not available (use Chrome/Edge)")?
            .dyn_into::<js_sys::Function>()
            .map_err(|_| "showDirectoryPicker is not a function")?,
        &window,
        &Array::new(),
    ).map_err(|e| format!("{:?}", e))?;

    let handle = JsFuture::from(js_sys::Promise::from(promise))
        .await
        .map_err(|e| format!("{:?}", e))?;

    let name_val = Reflect::get(&handle, &"name".into())
        .map_err(|e| format!("{:?}", e))?;
    let dir_name = name_val.as_string().unwrap_or_default();

    Ok((handle, dir_name))
}

/// Write bytes to a file inside a `FileSystemDirectoryHandle`.
pub async fn write_to_directory(dir_handle: &JsValue, filename: &str, data: &[u8]) -> Result<(), String> {
    if dir_handle.is_null() || dir_handle.is_undefined() {
        return Err("Directory handle is not available. Directory access requires Chrome or Edge.".to_string());
    }

    // const fileHandle = await dirHandle.getFileHandle(filename, { create: true });
    let get_file_handle_fn = Reflect::get(dir_handle, &"getFileHandle".into())
        .map_err(|e| format!("{:?}", e))?
        .dyn_into::<js_sys::Function>()
        .map_err(|_| "getFileHandle is not a function")?;

    let options = Object::new();
    Reflect::set(&options, &"create".into(), &JsValue::TRUE)
        .map_err(|e| format!("{:?}", e))?;

    let file_handle_promise = get_file_handle_fn.call2(dir_handle, &filename.into(), &options)
        .map_err(|e| format!("{:?}", e))?;
    let file_handle = JsFuture::from(js_sys::Promise::from(file_handle_promise))
        .await
        .map_err(|e| format!("{:?}", e))?;

    // Write data using existing logic
    write_to_handle_inner(&file_handle, data).await
}

/// Create a subdirectory inside a `FileSystemDirectoryHandle`.
/// Returns the new directory handle.
pub async fn create_subdirectory(dir_handle: &JsValue, name: &str) -> Result<JsValue, String> {
    if dir_handle.is_null() || dir_handle.is_undefined() {
        return Err("Directory handle is not available. Directory access requires Chrome or Edge.".to_string());
    }

    let get_dir_fn = Reflect::get(dir_handle, &"getDirectoryHandle".into())
        .map_err(|e| format!("{:?}", e))?
        .dyn_into::<js_sys::Function>()
        .map_err(|_| "getDirectoryHandle is not a function")?;

    let options = Object::new();
    Reflect::set(&options, &"create".into(), &JsValue::TRUE)
        .map_err(|e| format!("{:?}", e))?;

    let promise = get_dir_fn.call2(dir_handle, &name.into(), &options)
        .map_err(|e| format!("{:?}", e))?;
    let sub_handle = JsFuture::from(js_sys::Promise::from(promise))
        .await
        .map_err(|e| format!("{:?}", e))?;

    Ok(sub_handle)
}

/// Write a file into a subdirectory of a `FileSystemDirectoryHandle`.
/// Creates the subdirectory if it doesn't exist.
/// `path` can be "filename.ext" or "SubDir/filename.ext".
pub async fn write_to_directory_path(dir_handle: &JsValue, path: &str, data: &[u8]) -> Result<(), String> {
    if dir_handle.is_null() || dir_handle.is_undefined() {
        return Err("Directory handle is not available. Directory access requires Chrome or Edge.".to_string());
    }

    if let Some(slash_pos) = path.rfind('/') {
        let dir_part = &path[..slash_pos];
        let file_part = &path[slash_pos + 1..];
        // Create each directory level
        let mut current = dir_handle.clone();
        for segment in dir_part.split('/') {
            if !segment.is_empty() {
                current = create_subdirectory(&current, segment).await?;
            }
        }
        write_to_directory(&current, file_part, data).await
    } else {
        write_to_directory(dir_handle, path, data).await
    }
}

/// Pick a file with custom filter, read its contents, return `(bytes, filename)`.
pub async fn pick_and_open_filtered(
    description: &str,
    extensions: &[&str],
) -> Result<(Vec<u8>, String), String> {
    if !has_file_system_access() {
        let accept = extensions.join(",");
        return fallback_open_file(&accept).await;
    }

    let window: web_sys::Window = web_sys::window().ok_or("no window")?;

    let options = Object::new();
    Reflect::set(&options, &"multiple".into(), &JsValue::FALSE)
        .map_err(|e| format!("{:?}", e))?;

    let accept_obj = Object::new();
    let exts = Array::new();
    for ext in extensions {
        exts.push(&(*ext).into());
    }
    Reflect::set(&accept_obj, &"application/octet-stream".into(), &exts)
        .map_err(|e| format!("{:?}", e))?;

    let file_type = Object::new();
    Reflect::set(&file_type, &"description".into(), &description.into())
        .map_err(|e| format!("{:?}", e))?;
    Reflect::set(&file_type, &"accept".into(), &accept_obj)
        .map_err(|e| format!("{:?}", e))?;

    let types = Array::new();
    types.push(&file_type);
    Reflect::set(&options, &"types".into(), &types)
        .map_err(|e| format!("{:?}", e))?;

    let promise = Reflect::apply(
        &Reflect::get(&window, &"showOpenFilePicker".into())
            .map_err(|_| "showOpenFilePicker not available (use Chrome/Edge)")?
            .dyn_into::<js_sys::Function>()
            .map_err(|_| "showOpenFilePicker is not a function")?,
        &window,
        &Array::of1(&options),
    ).map_err(|e| format!("{:?}", e))?;

    let handles = JsFuture::from(js_sys::Promise::from(promise))
        .await
        .map_err(|e| format!("{:?}", e))?;
    let handles_arr: Array = handles.dyn_into().map_err(|_| "expected array")?;
    let handle = handles_arr.get(0);

    let file_name = Reflect::get(&handle, &"name".into())
        .map_err(|e| format!("{:?}", e))?
        .as_string()
        .unwrap_or_else(|| "unknown".to_string());

    let get_file_fn = Reflect::get(&handle, &"getFile".into())
        .map_err(|e| format!("{:?}", e))?
        .dyn_into::<js_sys::Function>()
        .map_err(|_| "getFile is not a function")?;
    let file_promise = get_file_fn.call0(&handle)
        .map_err(|e| format!("{:?}", e))?;
    let file = JsFuture::from(js_sys::Promise::from(file_promise))
        .await
        .map_err(|e| format!("{:?}", e))?;

    let array_buffer_fn = Reflect::get(&file, &"arrayBuffer".into())
        .map_err(|e| format!("{:?}", e))?
        .dyn_into::<js_sys::Function>()
        .map_err(|_| "arrayBuffer is not a function")?;
    let ab_promise = array_buffer_fn.call0(&file)
        .map_err(|e| format!("{:?}", e))?;
    let array_buffer = JsFuture::from(js_sys::Promise::from(ab_promise))
        .await
        .map_err(|e| format!("{:?}", e))?;

    let uint8 = Uint8Array::new(&array_buffer);
    let bytes = uint8.to_vec();

    Ok((bytes, file_name))
}
