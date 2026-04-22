//! Browser screen / window capture via `navigator.mediaDevices.getDisplayMedia()`.
//!
//! Phase A of the Live Capture Reference Layer feature. Provides:
//! - `pick_source()` — opens Chrome's native picker, stores the resulting stream
//! - `grab_frame()` — grabs the current video frame as RGBA bytes (cropped)
//! - `source_size()` — reports the source stream's native resolution
//! - `stop()` / `is_streaming()` / `is_ended()` — lifecycle
//!
//! v1 supports a single active capture source at a time. The browser's own
//! "Stop sharing" bar and the source-window-closing case are both surfaced via
//! the `onended` handler on the media stream track.
//!
//! All state lives in a thread_local RefCell; wasm32 is single-threaded.

use js_sys::{Object, Reflect};
use std::cell::RefCell;
use std::rc::Rc;
use wasm_bindgen::prelude::Closure;
use wasm_bindgen::{JsCast, JsValue};
use wasm_bindgen_futures::JsFuture;
use web_sys::{
    CanvasRenderingContext2d, HtmlCanvasElement, HtmlVideoElement, MediaStream, MediaStreamTrack,
};

/// Capture state held for the active stream (if any).
struct CaptureState {
    stream: MediaStream,
    video: HtmlVideoElement,
    canvas: HtmlCanvasElement,
    ctx: CanvasRenderingContext2d,
    /// Set to true when the source ends (source window closed, permission revoked,
    /// user clicked Chrome's "Stop sharing" bar).
    ended: Rc<std::cell::Cell<bool>>,
    /// Keep the onended closure alive for the lifetime of the stream.
    _on_ended: Closure<dyn FnMut()>,
    /// Last seen `video.currentTime` — used to avoid re-grabbing unchanged frames.
    last_video_time: f64,
    /// Wall-clock ms timestamp of last successful grab (for 30fps throttle).
    last_grab_ms: f64,
    /// Monotonically-increasing frame counter. Used by renderers to detect
    /// when the cached texture needs re-upload. `0` = no frame yet.
    frame_counter: u64,
    /// Latest cached frame (RGBA bytes + crop dims used to grab it).
    cached_frame: Option<CachedFrame>,
}

#[derive(Clone)]
struct CachedFrame {
    width: u32,
    height: u32,
    rgba: Vec<u8>,
    counter: u64,
}

/// Snapshot of the most recent captured frame, returned by `tick()` when new
/// pixels are available. `rgba` is `width * height * 4` bytes.
#[derive(Clone)]
pub struct Frame {
    pub width: u32,
    pub height: u32,
    pub rgba: Vec<u8>,
    /// Monotonic frame counter — caller can compare to last-seen to skip work.
    pub counter: u64,
}

thread_local! {
    static STATE: RefCell<Option<CaptureState>> = const { RefCell::new(None) };
    /// Source dims awaiting consumption by the next app update tick — set by the
    /// async `pick_source` handler, consumed in `YoYoPixApp::update`. This bridges
    /// the gap between the Promise resolving (no access to `&mut self`) and the
    /// next render tick (where we can create the Layer).
    static PENDING_ATTACH: RefCell<Option<(u32, u32)>> = const { RefCell::new(None) };
}

/// Summary of a newly-picked capture source.
#[derive(Debug, Clone, Copy)]
pub struct SourceInfo {
    pub width: u32,
    pub height: u32,
}

/// Open the browser's native capture-source picker and, on success, start the stream.
///
/// Returns the source's native width/height on success. If the user cancels the
/// picker, returns `Err("cancelled")`. On other failures, returns `Err(message)`.
///
/// Replaces any existing capture (stops the old stream first).
pub async fn pick_source() -> Result<SourceInfo, String> {
    // Stop any previous capture before starting a new one.
    stop();

    let window = web_sys::window().ok_or("no window")?;
    let navigator = window.navigator();

    // navigator.mediaDevices
    let media_devices = Reflect::get(&navigator, &"mediaDevices".into())
        .map_err(|_| "mediaDevices not available".to_string())?;
    if media_devices.is_undefined() || media_devices.is_null() {
        return Err("mediaDevices not available (requires HTTPS or localhost)".into());
    }

    // mediaDevices.getDisplayMedia({ video: { frameRate: 30 }, audio: false })
    let get_display_media_fn = Reflect::get(&media_devices, &"getDisplayMedia".into())
        .map_err(|_| "getDisplayMedia not available".to_string())?
        .dyn_into::<js_sys::Function>()
        .map_err(|_| "getDisplayMedia is not a function".to_string())?;

    let constraints = Object::new();
    let video_opts = Object::new();
    let _ = Reflect::set(&video_opts, &"frameRate".into(), &JsValue::from(30.0));
    let _ = Reflect::set(&constraints, &"video".into(), &video_opts);
    let _ = Reflect::set(&constraints, &"audio".into(), &JsValue::from(false));

    // Conditional Focus: if the browser supports CaptureController, attach one
    // so we can tell the browser NOT to auto-focus the captured surface after
    // the picker resolves. Keeps the YoSprite tab in front.
    // (Chrome/Edge 109+. Firefox/Safari: ignored — they don't auto-focus anyway.)
    let capture_controller: Option<JsValue> = {
        let ctor = Reflect::get(&window, &"CaptureController".into()).ok();
        match ctor {
            Some(c) if !c.is_undefined() && !c.is_null() => {
                match c.dyn_into::<js_sys::Function>() {
                    Ok(ctor_fn) => {
                        match js_sys::Reflect::construct(&ctor_fn, &js_sys::Array::new()) {
                            Ok(obj) => {
                                let _ = Reflect::set(
                                    &constraints,
                                    &"controller".into(),
                                    &obj,
                                );
                                Some(obj.into())
                            }
                            Err(_) => None,
                        }
                    }
                    Err(_) => None,
                }
            }
            _ => None,
        }
    };

    let promise = get_display_media_fn
        .call1(&media_devices, &constraints)
        .map_err(|e| format!("{:?}", e))?;

    let stream_js = match JsFuture::from(js_sys::Promise::from(promise)).await {
        Ok(s) => s,
        Err(e) => {
            // NotAllowedError = user cancelled the picker. Anything else is a real error.
            let name = Reflect::get(&e, &"name".into())
                .ok()
                .and_then(|v| v.as_string())
                .unwrap_or_default();
            if name == "NotAllowedError" {
                return Err("cancelled".into());
            }
            return Err(format!("getDisplayMedia failed: {:?}", e));
        }
    };

    // Spec: setFocusBehavior must be called synchronously after the promise
    // resolves (before any further await), otherwise the browser may have
    // already shifted focus. We're in the right spot here.
    if let Some(ctrl) = capture_controller.as_ref() {
        if let Ok(f) = Reflect::get(ctrl, &"setFocusBehavior".into()) {
            if let Ok(func) = f.dyn_into::<js_sys::Function>() {
                let _ = func.call1(ctrl, &JsValue::from_str("no-focus-change"));
            }
        }
    }

    let stream: MediaStream = stream_js
        .dyn_into()
        .map_err(|_| "expected MediaStream from getDisplayMedia".to_string())?;

    // Create a hidden <video> element, attach srcObject = stream, play.
    let document = window.document().ok_or("no document")?;
    let video: HtmlVideoElement = document
        .create_element("video")
        .map_err(|e| format!("{:?}", e))?
        .dyn_into()
        .map_err(|_| "failed to create video element".to_string())?;
    video.set_autoplay(true);
    video.set_muted(true);
    let _ = Reflect::set(&video, &"playsInline".into(), &JsValue::from(true));
    // Hide it off-DOM; getImageData works off offscreen canvas so we don't need it in DOM.
    // But some browsers require the element to be attached to render frames reliably, so
    // attach it hidden.
    video.style().set_property("position", "absolute").ok();
    video.style().set_property("left", "-99999px").ok();
    video.style().set_property("top", "-99999px").ok();
    video.style().set_property("width", "1px").ok();
    video.style().set_property("height", "1px").ok();
    video.style().set_property("pointer-events", "none").ok();
    video.style().set_property("opacity", "0").ok();
    document
        .body()
        .ok_or("no body")?
        .append_child(&video)
        .map_err(|e| format!("{:?}", e))?;

    // video.srcObject = stream
    Reflect::set(&video, &"srcObject".into(), &stream)
        .map_err(|e| format!("failed to set srcObject: {:?}", e))?;

    // video.play() returns a promise we should await so getVideoTracks settings are populated.
    let play_promise = video.play().map_err(|e| format!("{:?}", e))?;
    JsFuture::from(play_promise)
        .await
        .map_err(|e| format!("video.play rejected: {:?}", e))?;

    // Read the source's native resolution from the first video track's settings.
    // Fall back to video.videoWidth / videoHeight if needed.
    let tracks = stream.get_video_tracks();
    if tracks.length() == 0 {
        return Err("stream has no video tracks".into());
    }
    let track: MediaStreamTrack = tracks.get(0).dyn_into().map_err(|_| "bad track".to_string())?;

    // Attach onended handler to mark `ended` when the source is closed.
    let ended = Rc::new(std::cell::Cell::new(false));
    let ended_clone = ended.clone();
    let on_ended = Closure::<dyn FnMut()>::new(move || {
        ended_clone.set(true);
    });
    // track.addEventListener("ended", on_ended)
    track
        .add_event_listener_with_callback("ended", on_ended.as_ref().unchecked_ref())
        .map_err(|e| format!("addEventListener failed: {:?}", e))?;

    let (width, height) = source_dimensions(&track, &video);
    if width == 0 || height == 0 {
        return Err("could not determine source dimensions".into());
    }

    // Create an offscreen 2D canvas sized to the source for frame grabbing.
    let canvas: HtmlCanvasElement = document
        .create_element("canvas")
        .map_err(|e| format!("{:?}", e))?
        .dyn_into()
        .map_err(|_| "failed to create canvas".to_string())?;
    canvas.set_width(width);
    canvas.set_height(height);
    let ctx: CanvasRenderingContext2d = canvas
        .get_context("2d")
        .map_err(|e| format!("{:?}", e))?
        .ok_or("no 2d context")?
        .dyn_into()
        .map_err(|_| "bad 2d context".to_string())?;

    STATE.with(|s| {
        *s.borrow_mut() = Some(CaptureState {
            stream,
            video,
            canvas,
            ctx,
            ended,
            _on_ended: on_ended,
            last_video_time: -1.0,
            last_grab_ms: 0.0,
            frame_counter: 0,
            cached_frame: None,
        });
    });

    Ok(SourceInfo { width, height })
}

/// Read the current dimensions of the capture source. `track.getSettings().width/height`
/// is the authoritative source; fall back to `video.videoWidth/Height` which is the
/// decoded frame size.
fn source_dimensions(track: &MediaStreamTrack, video: &HtmlVideoElement) -> (u32, u32) {
    // track.getSettings() -> MediaTrackSettings (plain object with width/height fields)
    if let Ok(get_settings) = Reflect::get(track, &"getSettings".into()) {
        if let Ok(f) = get_settings.dyn_into::<js_sys::Function>() {
            if let Ok(settings) = f.call0(track) {
                let w = Reflect::get(&settings, &"width".into())
                    .ok()
                    .and_then(|v| v.as_f64())
                    .unwrap_or(0.0) as u32;
                let h = Reflect::get(&settings, &"height".into())
                    .ok()
                    .and_then(|v| v.as_f64())
                    .unwrap_or(0.0) as u32;
                if w > 0 && h > 0 {
                    return (w, h);
                }
            }
        }
    }
    (video.video_width(), video.video_height())
}

/// Current source dimensions for the active capture, if any.
pub fn source_size() -> Option<(u32, u32)> {
    STATE.with(|s| {
        s.borrow()
            .as_ref()
            .map(|cs| (cs.canvas.width(), cs.canvas.height()))
    })
}

/// Whether a capture is currently active.
pub fn is_streaming() -> bool {
    STATE.with(|s| {
        s.borrow()
            .as_ref()
            .map(|cs| !cs.ended.get())
            .unwrap_or(false)
    })
}

/// Whether the active capture has ended (source closed, permission revoked).
/// Returns false if there is no active capture at all.
pub fn is_ended() -> bool {
    STATE.with(|s| {
        s.borrow()
            .as_ref()
            .map(|cs| cs.ended.get())
            .unwrap_or(false)
    })
}

/// Grab a frame from the active capture, cropped to the given source-pixel region.
///
/// Returns `Ok(Some(rgba_bytes))` with `crop_w * crop_h * 4` bytes if a new frame
/// was available since the last grab. Returns `Ok(None)` if no new frame (caller
/// should keep using its previous texture). Returns `Err` if there is no active
/// capture or the crop is out of bounds.
pub fn grab_frame(
    crop_x: u32,
    crop_y: u32,
    crop_w: u32,
    crop_h: u32,
) -> Result<Option<Vec<u8>>, String> {
    STATE.with(|s| {
        let mut slot = s.borrow_mut();
        let cs = slot.as_mut().ok_or("no active capture")?;
        if cs.ended.get() {
            return Err("capture has ended".into());
        }

        // Clamp crop to source bounds.
        let src_w = cs.canvas.width();
        let src_h = cs.canvas.height();
        if crop_x >= src_w || crop_y >= src_h {
            return Err("crop out of bounds".into());
        }
        let crop_w = crop_w.min(src_w - crop_x);
        let crop_h = crop_h.min(src_h - crop_y);
        if crop_w == 0 || crop_h == 0 {
            return Err("crop has zero area".into());
        }

        // Skip if the video hasn't advanced since our last grab.
        let current_time = cs.video.current_time();
        if (current_time - cs.last_video_time).abs() < f64::EPSILON {
            return Ok(None);
        }
        cs.last_video_time = current_time;

        // Draw the entire video frame to our offscreen canvas, then getImageData on the crop.
        cs.ctx
            .draw_image_with_html_video_element(&cs.video, 0.0, 0.0)
            .map_err(|e| format!("drawImage failed: {:?}", e))?;

        let image_data = cs
            .ctx
            .get_image_data(crop_x as f64, crop_y as f64, crop_w as f64, crop_h as f64)
            .map_err(|e| format!("getImageData failed: {:?}", e))?;

        let clamped = image_data.data();
        // Clamped<Vec<u8>> -> Vec<u8>
        Ok(Some(clamped.0))
    })
}

/// Wall-clock timestamp in milliseconds since the Unix epoch (via performance.now
/// offset would be cleaner, but Date.now is simpler and we only need deltas).
fn now_ms() -> f64 {
    js_sys::Date::now()
}

/// Throttle interval for frame grabs (30 FPS cap). See plan §1.
const GRAB_INTERVAL_MS: f64 = 33.0;

/// Called once per UI frame while a reference layer is active. Internally
/// throttles grabs to 30 fps. Returns `Some(Frame)` only when a new frame
/// was actually captured (caller can use `frame.counter` for cache invalidation).
///
/// If the crop changes (e.g. user drags crop handles), pass the new values —
/// the cached frame will be invalidated automatically.
pub fn tick(crop_x: u32, crop_y: u32, crop_w: u32, crop_h: u32) -> Option<Frame> {
    // Fast path: nothing to do if no active capture or stream ended.
    if !is_streaming() {
        return None;
    }

    let now = now_ms();

    // Check throttle. If we grabbed recently, return the cached frame only if
    // the caller hasn't seen it yet (counter comparison is the caller's job —
    // we just return None here to avoid redundant copies).
    let last_grab = STATE.with(|s| s.borrow().as_ref().map(|cs| cs.last_grab_ms).unwrap_or(0.0));
    if now - last_grab < GRAB_INTERVAL_MS {
        return None;
    }

    match grab_frame(crop_x, crop_y, crop_w, crop_h) {
        Ok(Some(rgba)) => STATE.with(|s| {
            let mut slot = s.borrow_mut();
            let cs = slot.as_mut()?;
            cs.last_grab_ms = now;
            cs.frame_counter = cs.frame_counter.wrapping_add(1).max(1);
            let counter = cs.frame_counter;
            // clamp crop_w/h to match what grab_frame returned (it clamps to source bounds)
            let src_w = cs.canvas.width();
            let src_h = cs.canvas.height();
            let w = crop_w.min(src_w.saturating_sub(crop_x));
            let h = crop_h.min(src_h.saturating_sub(crop_y));
            cs.cached_frame = Some(CachedFrame {
                width: w,
                height: h,
                rgba: rgba.clone(),
                counter,
            });
            Some(Frame { width: w, height: h, rgba, counter })
        }),
        Ok(None) => None, // video didn't advance a frame since last grab
        Err(_) => None,   // e.g. ended between `is_streaming` check and grab
    }
}

/// Counter of the most recently cached frame. `0` = no frame yet / no capture.
/// Used by renderers to know whether to re-upload their GPU texture.
pub fn frame_counter() -> u64 {
    STATE.with(|s| {
        s.borrow()
            .as_ref()
            .and_then(|cs| cs.cached_frame.as_ref().map(|cf| cf.counter))
            .unwrap_or(0)
    })
}

/// Dimensions of the most recently cached frame (width, height) in source pixels.
pub fn cached_dims() -> Option<(u32, u32)> {
    STATE.with(|s| {
        s.borrow()
            .as_ref()
            .and_then(|cs| cs.cached_frame.as_ref().map(|cf| (cf.width, cf.height)))
    })
}

/// Clone the most recently cached RGBA bytes. Use sparingly — this is a copy.
/// Returns None if no frame has been captured yet.
pub fn cached_rgba() -> Option<Vec<u8>> {
    STATE.with(|s| {
        s.borrow()
            .as_ref()
            .and_then(|cs| cs.cached_frame.as_ref().map(|cf| cf.rgba.clone()))
    })
}

/// Sample a single RGBA pixel from the most recently cached frame.
/// `x` and `y` are in cached-frame pixel coordinates (i.e. within crop_w × crop_h).
/// Returns None if no frame is cached or if (x, y) is out of bounds.
pub fn sample_cached_pixel(x: u32, y: u32) -> Option<[u8; 4]> {
    STATE.with(|s| {
        let borrow = s.borrow();
        let cf = borrow.as_ref()?.cached_frame.as_ref()?;
        if x >= cf.width || y >= cf.height {
            return None;
        }
        let off = ((y * cf.width + x) * 4) as usize;
        if off + 3 >= cf.rgba.len() {
            return None;
        }
        Some([
            cf.rgba[off],
            cf.rgba[off + 1],
            cf.rgba[off + 2],
            cf.rgba[off + 3],
        ])
    })
}

/// Queue a source-dimensions pair for the next app update tick to consume.
/// Called from the async `pick_source` handler in the menu (where `&mut self`
/// is unavailable) so the app can create the Layer and attach the source on
/// the next render tick.
pub fn queue_attach(source_w: u32, source_h: u32) {
    PENDING_ATTACH.with(|q| *q.borrow_mut() = Some((source_w, source_h)));
}

/// Consume the pending attach dims, if any. Returns None when there is nothing
/// to process. Call from `YoYoPixApp::update` near the start of the tick.
pub fn take_queued_attach() -> Option<(u32, u32)> {
    PENDING_ATTACH.with(|q| q.borrow_mut().take())
}

/// Stop the active capture (if any): end all tracks, remove the video element,
/// drop state. Safe to call when nothing is active.
pub fn stop() {
    STATE.with(|s| {
        if let Some(cs) = s.borrow_mut().take() {
            // Stop all tracks.
            let tracks = cs.stream.get_tracks();
            for i in 0..tracks.length() {
                if let Ok(t) = tracks.get(i).dyn_into::<MediaStreamTrack>() {
                    t.stop();
                }
            }
            // Remove the hidden video element from the DOM.
            if let Some(parent) = cs.video.parent_node() {
                let _ = parent.remove_child(&cs.video);
            }
            // cs dropped here -> _on_ended closure freed
        }
    });
}
