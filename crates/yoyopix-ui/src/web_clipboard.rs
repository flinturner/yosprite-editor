//! Browser Clipboard API interop for reading/writing images via the system clipboard.

use wasm_bindgen::JsCast;
use wasm_bindgen_futures::JsFuture;
use js_sys::{Array, Reflect, Uint8Array};

/// Attempt to read an image from the browser clipboard via `navigator.clipboard.read()`.
///
/// Returns `Ok(Some(bytes))` if an image was found, `Ok(None)` if no image items
/// were present, or `Err(msg)` on failure (e.g. permission denied).
pub async fn read_clipboard_image() -> Result<Option<Vec<u8>>, String> {
    let window: web_sys::Window = web_sys::window().ok_or("no window")?;
    let navigator: web_sys::Navigator = window.navigator();

    // navigator.clipboard
    let clipboard = Reflect::get(&navigator, &"clipboard".into())
        .map_err(|_| "clipboard API not available".to_string())?;
    if clipboard.is_undefined() || clipboard.is_null() {
        return Err("clipboard API not available".into());
    }

    // clipboard.read() -> Promise<ClipboardItem[]>
    let read_fn = Reflect::get(&clipboard, &"read".into())
        .map_err(|_| "clipboard.read not available".to_string())?
        .dyn_into::<js_sys::Function>()
        .map_err(|_| "clipboard.read is not a function".to_string())?;

    let promise = read_fn.call0(&clipboard)
        .map_err(|e| format!("{:?}", e))?;
    let items = JsFuture::from(js_sys::Promise::from(promise))
        .await
        .map_err(|e| format!("{:?}", e))?;

    let items_arr: Array = items.dyn_into()
        .map_err(|_| "expected array from clipboard.read()".to_string())?;

    // Iterate ClipboardItems looking for image/*
    for i in 0..items_arr.length() {
        let item = items_arr.get(i);

        // item.types -> string[]
        let types_val = Reflect::get(&item, &"types".into())
            .map_err(|e| format!("{:?}", e))?;
        let types_arr: Array = types_val.dyn_into()
            .map_err(|_| "expected types array".to_string())?;

        for j in 0..types_arr.length() {
            let mime = types_arr.get(j);
            let mime_str = mime.as_string().unwrap_or_default();
            if !mime_str.starts_with("image/") {
                continue;
            }

            // item.getType(mime) -> Promise<Blob>
            let get_type_fn = Reflect::get(&item, &"getType".into())
                .map_err(|e| format!("{:?}", e))?
                .dyn_into::<js_sys::Function>()
                .map_err(|_| "getType is not a function".to_string())?;
            let blob_promise = get_type_fn.call1(&item, &mime)
                .map_err(|e| format!("{:?}", e))?;
            let blob = JsFuture::from(js_sys::Promise::from(blob_promise))
                .await
                .map_err(|e| format!("{:?}", e))?;

            // blob.arrayBuffer() -> Promise<ArrayBuffer>
            let blob: web_sys::Blob = blob.dyn_into()
                .map_err(|_| "expected Blob".to_string())?;
            let ab_promise = blob.array_buffer();
            let array_buffer = JsFuture::from(ab_promise)
                .await
                .map_err(|e| format!("{:?}", e))?;

            let uint8 = Uint8Array::new(&array_buffer);
            return Ok(Some(uint8.to_vec()));
        }
    }

    Ok(None)
}

/// Attempt to read text from the browser clipboard via `navigator.clipboard.readText()`.
pub async fn read_clipboard_text() -> Result<Option<String>, String> {
    let window: web_sys::Window = web_sys::window().ok_or("no window")?;
    let navigator: web_sys::Navigator = window.navigator();

    let clipboard = Reflect::get(&navigator, &"clipboard".into())
        .map_err(|_| "clipboard API not available".to_string())?;
    if clipboard.is_undefined() || clipboard.is_null() {
        return Err("clipboard API not available".into());
    }

    let read_text_fn = Reflect::get(&clipboard, &"readText".into())
        .map_err(|_| "clipboard.readText not available".to_string())?
        .dyn_into::<js_sys::Function>()
        .map_err(|_| "clipboard.readText is not a function".to_string())?;

    let promise = read_text_fn.call0(&clipboard)
        .map_err(|e| format!("{:?}", e))?;
    let result = JsFuture::from(js_sys::Promise::from(promise))
        .await
        .map_err(|e| format!("{:?}", e))?;

    match result.as_string() {
        Some(text) if !text.is_empty() => Ok(Some(text)),
        _ => Ok(None),
    }
}

/// Write an RGBA image to the browser clipboard as PNG via `navigator.clipboard.write()`.
///
/// `rgba_data` must be `width * height * 4` bytes (RGBA order).
/// This is fire-and-forget from the caller's perspective.
pub async fn write_clipboard_image(rgba_data: &[u8], width: u32, height: u32) -> Result<(), String> {
    // Encode RGBA pixels as PNG in memory
    let img_buf = image::RgbaImage::from_raw(width, height, rgba_data.to_vec())
        .ok_or("invalid RGBA dimensions")?;
    let mut cursor = std::io::Cursor::new(Vec::new());
    img_buf.write_to(&mut cursor, image::ImageFormat::Png)
        .map_err(|e| format!("PNG encode error: {}", e))?;
    let png_bytes = cursor.into_inner();

    let window: web_sys::Window = web_sys::window().ok_or("no window")?;
    let navigator: web_sys::Navigator = window.navigator();

    let clipboard = Reflect::get(&navigator, &"clipboard".into())
        .map_err(|_| "clipboard API not available".to_string())?;
    if clipboard.is_undefined() || clipboard.is_null() {
        return Err("clipboard API not available".into());
    }

    // Create a Blob from the PNG bytes via JS constructor
    let uint8 = Uint8Array::new_with_length(png_bytes.len() as u32);
    uint8.copy_from(&png_bytes);
    let blob_parts = Array::new();
    blob_parts.push(&uint8);
    let blob_opts = js_sys::Object::new();
    Reflect::set(&blob_opts, &"type".into(), &"image/png".into())
        .map_err(|e| format!("{:?}", e))?;
    let blob_ctor = Reflect::get(&js_sys::global(), &"Blob".into())
        .map_err(|_| "Blob not available".to_string())?
        .dyn_into::<js_sys::Function>()
        .map_err(|_| "Blob is not a constructor".to_string())?;
    let blob = Reflect::construct(&blob_ctor, &Array::of2(&blob_parts, &blob_opts))
        .map_err(|e| format!("Blob creation error: {:?}", e))?;

    // new ClipboardItem({ "image/png": blob })
    let item_obj = js_sys::Object::new();
    Reflect::set(&item_obj, &"image/png".into(), &blob)
        .map_err(|e| format!("{:?}", e))?;

    // ClipboardItem constructor
    let clipboard_item_ctor = Reflect::get(&js_sys::global(), &"ClipboardItem".into())
        .map_err(|_| "ClipboardItem not available".to_string())?
        .dyn_into::<js_sys::Function>()
        .map_err(|_| "ClipboardItem is not a constructor".to_string())?;
    let clipboard_item = Reflect::construct(&clipboard_item_ctor, &Array::of1(&item_obj))
        .map_err(|e| format!("ClipboardItem construct error: {:?}", e))?;

    // clipboard.write([clipboardItem])
    let write_fn = Reflect::get(&clipboard, &"write".into())
        .map_err(|_| "clipboard.write not available".to_string())?
        .dyn_into::<js_sys::Function>()
        .map_err(|_| "clipboard.write is not a function".to_string())?;
    let items_array = Array::of1(&clipboard_item);
    let promise = write_fn.call1(&clipboard, &items_array)
        .map_err(|e| format!("{:?}", e))?;
    JsFuture::from(js_sys::Promise::from(promise))
        .await
        .map_err(|e| format!("clipboard.write failed: {:?}", e))?;

    Ok(())
}
