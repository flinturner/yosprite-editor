//! Manages HTML iframe elements overlaid on the egui canvas for mood board WebPage nodes.

use std::collections::{HashMap, HashSet};
use wasm_bindgen::JsCast;
use crate::mood_board::{MoodBoardNode, MoodBoardCamera, NodeId};

/// Manages a set of HTML `<iframe>` elements positioned over the egui canvas.
#[derive(Default)]
pub struct IframeManager {
    iframes: HashMap<NodeId, web_sys::HtmlIFrameElement>,
    /// Node IDs whose iframes failed to load (X-Frame-Options, network error, etc.)
    pub failed: HashSet<NodeId>,
}

impl IframeManager {
    pub fn new() -> Self {
        Self { iframes: HashMap::new(), failed: HashSet::new() }
    }

    /// Ensure an iframe exists for the given node. Creates one if missing.
    /// Known iframe-blocking sites are marked as failed immediately (no iframe created).
    pub fn ensure_iframe(&mut self, node_id: NodeId, url: &str) {
        if self.iframes.contains_key(&node_id) || self.failed.contains(&node_id) {
            return;
        }

        // Known blockers → mark failed, don't create an iframe at all
        if is_known_iframe_blocker(url) {
            self.failed.insert(node_id);
            return;
        }

        let Some(window) = web_sys::window() else { return };
        let Some(doc) = window.document() else { return };
        let Some(body) = doc.body() else { return };

        let Ok(el) = doc.create_element("iframe") else { return };
        let Ok(iframe) = el.dyn_into::<web_sys::HtmlIFrameElement>() else { return };

        let embed_url = normalize_embed_url(url);
        iframe.set_src(&embed_url);

        let _ = iframe.set_attribute("frameborder", "0");
        let _ = iframe.set_attribute("allow", "accelerometer; autoplay; clipboard-write; encrypted-media; gyroscope; picture-in-picture; web-share");
        let _ = iframe.set_attribute("allowfullscreen", "true");
        let _ = iframe.set_attribute("referrerpolicy", "no-referrer");
        let _ = iframe.set_attribute("loading", "lazy");
        let _ = iframe.set_attribute("sandbox", "allow-scripts allow-same-origin allow-popups allow-forms allow-downloads");

        let style = iframe.style();
        let _ = style.set_property("position", "fixed");
        let _ = style.set_property("border", "none");
        let _ = style.set_property("border-radius", "0 0 6px 6px");
        let _ = style.set_property("z-index", "10");
        let _ = style.set_property("background", "#1a1a2e");
        let _ = style.set_property("display", "none"); // hidden until positioned
        let _ = style.set_property("pointer-events", "auto");

        let _ = body.append_child(&iframe);
        self.iframes.insert(node_id, iframe);
    }

    /// Sync all iframe positions to match node screen rects. Hides off-screen iframes.
    /// `title_bar_h` is the height of the title bar drawn by egui above the iframe.
    pub fn sync_positions(
        &self,
        nodes: &[MoodBoardNode],
        camera: &MoodBoardCamera,
        panel_center: egui::Pos2,
        panel_rect: egui::Rect,
        title_bar_h: f32,
    ) {
        for (&node_id, iframe) in &self.iframes {
            // Hide iframes that failed to load — fallback body shows through
            if self.failed.contains(&node_id) {
                let _ = iframe.style().set_property("display", "none");
                continue;
            }

            let Some(node) = nodes.iter().find(|n| n.id == node_id) else {
                let _ = iframe.style().set_property("display", "none");
                continue;
            };

            let tl = camera.board_to_screen(node.x, node.y, panel_center);
            let br = camera.board_to_screen(node.x + node.width, node.y + node.height, panel_center);

            // Offset top by title bar height
            let iframe_top = tl.y + title_bar_h;
            let iframe_left = tl.x;
            let iframe_w = br.x - tl.x;
            let iframe_h = br.y - iframe_top;

            // Clip to panel bounds — hide if fully outside
            if br.x < panel_rect.left() || tl.x > panel_rect.right()
                || br.y < panel_rect.top() || iframe_top > panel_rect.bottom()
                || iframe_w < 1.0 || iframe_h < 1.0
            {
                let _ = iframe.style().set_property("display", "none");
                continue;
            }

            let style = iframe.style();
            let _ = style.set_property("display", "block");
            let _ = style.set_property("left", &format!("{}px", iframe_left));
            let _ = style.set_property("top", &format!("{}px", iframe_top));
            let _ = style.set_property("width", &format!("{}px", iframe_w));
            let _ = style.set_property("height", &format!("{}px", iframe_h));
        }
    }

    /// Toggle pointer-events on all iframes (disable during pan/drag, enable at rest).
    pub fn set_interactive(&self, interactive: bool) {
        let val = if interactive { "auto" } else { "none" };
        for iframe in self.iframes.values() {
            let _ = iframe.style().set_property("pointer-events", val);
        }
    }

    /// Remove a single iframe by node ID.
    pub fn remove_iframe(&mut self, node_id: NodeId) {
        if let Some(iframe) = self.iframes.remove(&node_id) {
            let _ = iframe.remove();
        }
    }

    /// Hide all iframes (e.g. when switching away from mood board tab).
    pub fn hide_all(&self) {
        for iframe in self.iframes.values() {
            let _ = iframe.style().set_property("display", "none");
        }
    }

    /// Remove all iframes from DOM.
    pub fn clear_all(&mut self) {
        for (_, iframe) in self.iframes.drain() {
            let _ = iframe.remove();
        }
    }

    /// Remove iframes for nodes that no longer exist.
    pub fn cleanup_stale(&mut self, nodes: &[MoodBoardNode]) {
        let live_ids: std::collections::HashSet<NodeId> = nodes.iter().map(|n| n.id).collect();
        let stale: Vec<NodeId> = self.iframes.keys()
            .filter(|id| !live_ids.contains(id))
            .copied()
            .collect();
        for id in stale {
            self.remove_iframe(id);
        }
    }
}

/// Sites known to block iframe embedding via X-Frame-Options or CSP.
/// YouTube is special: embeds work, but regular pages don't.
pub fn is_known_iframe_blocker(url: &str) -> bool {
    let lower = url.to_lowercase();

    // YouTube: only /embed/ URLs work in iframes. All other youtube.com pages
    // (homepage, channels, /watch, /shorts) set X-Frame-Options: sameorigin.
    if (lower.contains("youtube.com") || lower.contains("youtu.be"))
        && !lower.contains("/embed/")
    {
        // If it's a /watch?v= URL, normalize_embed_url will convert it,
        // so we don't block those — they get rewritten to /embed/.
        if extract_youtube_id(&lower).is_some() {
            return false; // will be converted to /embed/ — allow
        }
        return true; // homepage, channel, shorts, etc. — block
    }

    let blockers = [
        "twitter.com", "x.com",
        "facebook.com", "fb.com",
        "instagram.com",
        "linkedin.com",
        "reddit.com",
        "github.com",
        "google.com", "google.co",
        "amazon.com",
        "netflix.com",
        "apple.com",
        "microsoft.com",
        "tiktok.com",
        "pinterest.com",
        "twitch.tv",
        "discord.com",
        "stackoverflow.com",
        "medium.com",
    ];
    blockers.iter().any(|domain| {
        lower.contains(&format!("//{}", domain))
            || lower.contains(&format!("//www.{}", domain))
            || lower.contains(&format!(".{}", domain))
    })
}

/// Convert common URLs to their embeddable equivalents.
fn normalize_embed_url(url: &str) -> String {
    // YouTube: /watch?v=ID → /embed/ID
    if let Some(video_id) = extract_youtube_id(url) {
        return format!("https://www.youtube.com/embed/{}", video_id);
    }
    // Vimeo: vimeo.com/ID → player.vimeo.com/video/ID
    if url.contains("vimeo.com/") && !url.contains("player.vimeo.com") {
        if let Some(id) = url.rsplit('/').next() {
            if id.chars().all(|c| c.is_ascii_digit()) {
                return format!("https://player.vimeo.com/video/{}", id);
            }
        }
    }
    url.to_string()
}

fn extract_youtube_id(url: &str) -> Option<&str> {
    // youtube.com/watch?v=ID
    if let Some(pos) = url.find("v=") {
        let after = &url[pos + 2..];
        let end = after.find(|c: char| c == '&' || c == '#' || c == ' ').unwrap_or(after.len());
        if end > 0 {
            return Some(&after[..end]);
        }
    }
    // youtu.be/ID
    if url.contains("youtu.be/") {
        if let Some(pos) = url.find("youtu.be/") {
            let after = &url[pos + 9..];
            let end = after.find(|c: char| c == '?' || c == '#' || c == ' ').unwrap_or(after.len());
            if end > 0 {
                return Some(&after[..end]);
            }
        }
    }
    // youtube.com/embed/ID (already embedded)
    if url.contains("/embed/") {
        return None; // already correct
    }
    None
}

/// Check if a string looks like a URL.
pub fn looks_like_url(text: &str) -> bool {
    let trimmed = text.trim();
    (trimmed.starts_with("http://") || trimmed.starts_with("https://"))
        && trimmed.len() > 10
        && !trimmed.contains('\n')
}

/// A single full-panel iframe for embedding the React mood board app.
pub struct FullPanelIframe {
    iframe: Option<web_sys::HtmlIFrameElement>,
    current_url: String,
}

impl Default for FullPanelIframe {
    fn default() -> Self {
        Self { iframe: None, current_url: String::new() }
    }
}

impl FullPanelIframe {
    pub fn new() -> Self {
        Self::default()
    }

    /// Show the iframe at the given URL, filling the given screen rect.
    /// If the URL hasn't changed, just un-hides and repositions without recreating.
    pub fn show(&mut self, url: &str, rect: egui::Rect) {
        let document = web_sys::window()
            .and_then(|w| w.document())
            .expect("no document");

        // Only create a new iframe if we don't have one yet
        if self.iframe.is_none() {
            let iframe: web_sys::HtmlIFrameElement = document
                .create_element("iframe")
                .expect("create iframe")
                .unchecked_into();

            iframe.set_src(url);
            let style = iframe.style();
            let _ = style.set_property("position", "fixed");
            let _ = style.set_property("border", "none");
            let _ = style.set_property("z-index", "10");
            let _ = style.set_property("background", "#1e1e22");

            // Sandbox with necessary permissions
            let _ = iframe.set_attribute(
                "sandbox",
                "allow-scripts allow-same-origin allow-popups allow-forms allow-downloads",
            );
            let _ = iframe.set_attribute("allow", "clipboard-write");

            document.body().expect("no body").append_child(&iframe).expect("append iframe");

            self.iframe = Some(iframe);
            self.current_url = url.to_string();
        } else if self.current_url != url {
            // URL changed (different board) — navigate existing iframe instead of recreating
            if let Some(ref iframe) = self.iframe {
                iframe.set_src(url);
            }
            self.current_url = url.to_string();
        }

        // Position the iframe to fill the rect and ensure it's visible
        if let Some(ref iframe) = self.iframe {
            let style = iframe.style();
            let _ = style.set_property("left", &format!("{}px", rect.min.x));
            let _ = style.set_property("top", &format!("{}px", rect.min.y));
            let _ = style.set_property("width", &format!("{}px", rect.width()));
            let _ = style.set_property("height", &format!("{}px", rect.height()));
            let _ = style.set_property("display", "block");
            let _ = style.set_property("visibility", "visible");
            let _ = style.set_property("pointer-events", "auto");
        }
    }

    /// Hide the iframe (when switching away from mood board workspace).
    /// Uses visibility:hidden instead of display:none to preserve the
    /// React canvas/WebGL context inside the iframe.
    pub fn hide(&self) {
        if let Some(ref iframe) = self.iframe {
            let style = iframe.style();
            let _ = style.set_property("visibility", "hidden");
            let _ = style.set_property("pointer-events", "none");
            // Move offscreen so it doesn't interfere with egui hit-testing
            let _ = style.set_property("left", "-9999px");
        }
    }

    /// Send the iframe behind the egui canvas so menus/popups render on top.
    /// Call with `true` when any egui popup/menu/dropdown is open.
    pub fn set_behind(&self, behind: bool) {
        if let Some(ref iframe) = self.iframe {
            let style = iframe.style();
            if behind {
                // z-index below egui canvas (which is at default/auto)
                let _ = style.set_property("z-index", "-1");
                let _ = style.set_property("pointer-events", "none");
            } else {
                let _ = style.set_property("z-index", "10");
                let _ = style.set_property("pointer-events", "auto");
            }
        }
    }

    /// Remove the iframe from the DOM entirely.
    pub fn remove(&mut self) {
        if let Some(iframe) = self.iframe.take() {
            let _ = iframe.remove();
        }
        self.current_url.clear();
    }
}

/// Extract a display title from a URL (domain + path start).
pub fn title_from_url(url: &str) -> String {
    let without_scheme = url
        .strip_prefix("https://")
        .or_else(|| url.strip_prefix("http://"))
        .unwrap_or(url);
    let truncated = if without_scheme.len() > 50 {
        format!("{}...", &without_scheme[..47])
    } else {
        without_scheme.to_string()
    };
    truncated
}
