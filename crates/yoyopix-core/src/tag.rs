use crate::types::FrameIndex;

/// Animation playback direction for a tag.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Default)]
pub enum TagDirection {
    #[default]
    Forward,
    Reverse,
    PingPong,
}

impl TagDirection {
    pub fn label(&self) -> &'static str {
        match self {
            TagDirection::Forward => "Forward",
            TagDirection::Reverse => "Reverse",
            TagDirection::PingPong => "Ping-Pong",
        }
    }

    pub fn symbol(&self) -> &'static str {
        match self {
            TagDirection::Forward => "→",
            TagDirection::Reverse => "←",
            TagDirection::PingPong => "↔",
        }
    }
}

/// A unique identifier for a tag.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct TagId(pub u64);

impl TagId {
    pub fn new() -> Self {
        use std::sync::atomic::{AtomicU64, Ordering};
        static COUNTER: AtomicU64 = AtomicU64::new(1);
        TagId(COUNTER.fetch_add(1, Ordering::Relaxed))
    }
}

impl Default for TagId {
    fn default() -> Self {
        Self::new()
    }
}

/// A named frame range for organizing animation sequences.
/// Tags define logical animation segments (e.g., "Walk", "Jump", "Idle").
#[derive(Clone, Debug)]
pub struct Tag {
    pub id: TagId,
    pub name: String,
    pub from_frame: FrameIndex,
    pub to_frame: FrameIndex,
    pub direction: TagDirection,
    pub color: TagColor,
}

/// Predefined tag colors (similar to Aseprite).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Default)]
pub enum TagColor {
    #[default]
    Gray,
    Red,
    Orange,
    Yellow,
    Green,
    Blue,
    Purple,
}

impl TagColor {
    pub fn to_rgb(&self) -> [u8; 3] {
        match self {
            TagColor::Gray => [128, 128, 128],
            TagColor::Red => [200, 80, 80],
            TagColor::Orange => [200, 140, 80],
            TagColor::Yellow => [200, 200, 80],
            TagColor::Green => [80, 200, 80],
            TagColor::Blue => [80, 140, 200],
            TagColor::Purple => [160, 80, 200],
        }
    }

    pub fn all() -> &'static [TagColor] {
        &[
            TagColor::Gray,
            TagColor::Red,
            TagColor::Orange,
            TagColor::Yellow,
            TagColor::Green,
            TagColor::Blue,
            TagColor::Purple,
        ]
    }

    pub fn label(&self) -> &'static str {
        match self {
            TagColor::Gray => "Gray",
            TagColor::Red => "Red",
            TagColor::Orange => "Orange",
            TagColor::Yellow => "Yellow",
            TagColor::Green => "Green",
            TagColor::Blue => "Blue",
            TagColor::Purple => "Purple",
        }
    }
}

impl Tag {
    /// Create a new tag spanning the given frame range.
    pub fn new(name: impl Into<String>, from_frame: FrameIndex, to_frame: FrameIndex) -> Self {
        Self {
            id: TagId::new(),
            name: name.into(),
            from_frame,
            to_frame,
            direction: TagDirection::default(),
            color: TagColor::default(),
        }
    }

    /// Returns the number of frames in this tag.
    pub fn frame_count(&self) -> u32 {
        if self.to_frame >= self.from_frame {
            self.to_frame - self.from_frame + 1
        } else {
            0
        }
    }

    /// Check if a frame is within this tag's range.
    pub fn contains_frame(&self, frame: FrameIndex) -> bool {
        frame >= self.from_frame && frame <= self.to_frame
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn tag_frame_range() {
        let tag = Tag::new("Walk", 0, 5);
        assert_eq!(tag.frame_count(), 6);
        assert!(tag.contains_frame(0));
        assert!(tag.contains_frame(3));
        assert!(tag.contains_frame(5));
        assert!(!tag.contains_frame(6));
    }

    #[test]
    fn tag_id_unique() {
        let id1 = TagId::new();
        let id2 = TagId::new();
        assert_ne!(id1, id2);
    }
}
