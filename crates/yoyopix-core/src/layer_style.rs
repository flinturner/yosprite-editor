use crate::blend::BlendMode;
use crate::color::Rgba;

/// All layer style effects for a single layer.
#[derive(Clone, Debug, Default, serde::Serialize, serde::Deserialize)]
pub struct LayerStyle {
    pub drop_shadow: Option<DropShadowStyle>,
    pub inner_shadow: Option<InnerShadowStyle>,
    pub outer_glow: Option<OuterGlowStyle>,
    pub inner_glow: Option<InnerGlowStyle>,
    pub stroke: Option<StrokeStyle>,
}

impl LayerStyle {
    /// Returns true if any effect is present (regardless of enabled state).
    pub fn has_any_effect(&self) -> bool {
        self.drop_shadow.is_some()
            || self.inner_shadow.is_some()
            || self.outer_glow.is_some()
            || self.inner_glow.is_some()
            || self.stroke.is_some()
    }

    /// Returns true if any effect is present AND enabled.
    pub fn has_any_enabled(&self) -> bool {
        self.drop_shadow.as_ref().is_some_and(|s| s.enabled)
            || self.inner_shadow.as_ref().is_some_and(|s| s.enabled)
            || self.outer_glow.as_ref().is_some_and(|s| s.enabled)
            || self.inner_glow.as_ref().is_some_and(|s| s.enabled)
            || self.stroke.as_ref().is_some_and(|s| s.enabled)
    }
}

// ─── Drop Shadow ─────────────────────────────────────────────────────────────

#[derive(Clone, Debug, serde::Serialize, serde::Deserialize)]
pub struct DropShadowStyle {
    pub enabled: bool,
    pub blend_mode: BlendMode,
    pub color: Rgba,
    /// 0–255
    pub opacity: u8,
    /// Light source angle in degrees (0–360). Shadow is cast opposite.
    pub angle_deg: f32,
    /// Offset distance in pixels.
    pub distance: u32,
    /// Choke percentage (0–100). Higher = harder edge before blur.
    pub spread: u8,
    /// Gaussian blur radius in pixels.
    pub size: u32,
    /// If true, subtract the layer's own alpha from the shadow.
    pub layer_knocks_out: bool,
}

impl Default for DropShadowStyle {
    fn default() -> Self {
        Self {
            enabled: true,
            blend_mode: BlendMode::Multiply,
            color: Rgba::new(0, 0, 0, 255),
            opacity: 122, // ~48%
            angle_deg: 120.0,
            distance: 5,
            spread: 0,
            size: 5,
            layer_knocks_out: false,
        }
    }
}

// ─── Inner Shadow ────────────────────────────────────────────────────────────

#[derive(Clone, Debug, serde::Serialize, serde::Deserialize)]
pub struct InnerShadowStyle {
    pub enabled: bool,
    pub blend_mode: BlendMode,
    pub color: Rgba,
    pub opacity: u8,
    pub angle_deg: f32,
    pub distance: u32,
    pub spread: u8,
    pub size: u32,
}

impl Default for InnerShadowStyle {
    fn default() -> Self {
        Self {
            enabled: true,
            blend_mode: BlendMode::Multiply,
            color: Rgba::new(0, 0, 0, 255),
            opacity: 191, // ~75%
            angle_deg: 120.0,
            distance: 5,
            spread: 0,
            size: 5,
        }
    }
}

// ─── Outer Glow ──────────────────────────────────────────────────────────────

#[derive(Clone, Debug, serde::Serialize, serde::Deserialize)]
pub struct OuterGlowStyle {
    pub enabled: bool,
    pub blend_mode: BlendMode,
    pub color: Rgba,
    pub opacity: u8,
    /// Choke percentage (0–100).
    pub spread: u8,
    /// Blur radius in pixels.
    pub size: u32,
}

impl Default for OuterGlowStyle {
    fn default() -> Self {
        Self {
            enabled: true,
            blend_mode: BlendMode::Screen,
            color: Rgba::new(255, 255, 190, 255),
            opacity: 191,
            spread: 0,
            size: 5,
        }
    }
}

// ─── Inner Glow ──────────────────────────────────────────────────────────────

#[derive(Clone, Copy, Debug, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub enum InnerGlowSource {
    Edge,
    Center,
}

impl Default for InnerGlowSource {
    fn default() -> Self {
        Self::Edge
    }
}

#[derive(Clone, Debug, serde::Serialize, serde::Deserialize)]
pub struct InnerGlowStyle {
    pub enabled: bool,
    pub blend_mode: BlendMode,
    pub color: Rgba,
    pub opacity: u8,
    pub spread: u8,
    pub size: u32,
    pub source: InnerGlowSource,
}

impl Default for InnerGlowStyle {
    fn default() -> Self {
        Self {
            enabled: true,
            blend_mode: BlendMode::Screen,
            color: Rgba::new(255, 255, 190, 255),
            opacity: 191,
            spread: 0,
            size: 5,
            source: InnerGlowSource::Edge,
        }
    }
}

// ─── Stroke ──────────────────────────────────────────────────────────────────

#[derive(Clone, Copy, Debug, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub enum StrokePosition {
    Outside,
    Inside,
    Center,
}

impl Default for StrokePosition {
    fn default() -> Self {
        Self::Outside
    }
}

#[derive(Clone, Debug, serde::Serialize, serde::Deserialize)]
pub struct StrokeStyle {
    pub enabled: bool,
    pub size: u32,
    pub position: StrokePosition,
    pub blend_mode: BlendMode,
    pub color: Rgba,
    pub opacity: u8,
}

impl Default for StrokeStyle {
    fn default() -> Self {
        Self {
            enabled: true,
            size: 1,
            position: StrokePosition::Outside,
            blend_mode: BlendMode::Normal,
            color: Rgba::new(0, 0, 0, 255),
            opacity: 255,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn default_layer_style_has_no_effects() {
        let style = LayerStyle::default();
        assert!(!style.has_any_effect());
        assert!(!style.has_any_enabled());
    }

    #[test]
    fn has_any_effect_detects_present() {
        let mut style = LayerStyle::default();
        style.drop_shadow = Some(DropShadowStyle::default());
        assert!(style.has_any_effect());
        assert!(style.has_any_enabled());
    }

    #[test]
    fn has_any_enabled_respects_flag() {
        let mut style = LayerStyle::default();
        let mut ds = DropShadowStyle::default();
        ds.enabled = false;
        style.drop_shadow = Some(ds);
        assert!(style.has_any_effect());
        assert!(!style.has_any_enabled());
    }
}
