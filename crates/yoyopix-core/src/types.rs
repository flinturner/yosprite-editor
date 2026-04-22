use std::sync::atomic::{AtomicU64, Ordering};

/// Frame index (0-based)
pub type FrameIndex = u32;

/// Unique identifier for layers
#[derive(Clone, Copy, PartialEq, Eq, Hash, Debug, serde::Serialize, serde::Deserialize)]
pub struct LayerId(pub u64);

/// Unique identifier for cels
#[derive(Clone, Copy, PartialEq, Eq, Hash, Debug)]
pub struct CelId(pub u64);

/// Canvas position
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Point {
    pub x: i32,
    pub y: i32,
}

impl Point {
    pub fn new(x: i32, y: i32) -> Self {
        Self { x, y }
    }
}

/// Canvas rectangle
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Rect {
    pub x: i32,
    pub y: i32,
    pub width: u32,
    pub height: u32,
}

impl Rect {
    pub fn new(x: i32, y: i32, width: u32, height: u32) -> Self {
        Self { x, y, width, height }
    }
}

// Global ID counters
static NEXT_LAYER_ID: AtomicU64 = AtomicU64::new(1);
static NEXT_CEL_ID: AtomicU64 = AtomicU64::new(1);

impl LayerId {
    pub fn next() -> Self {
        Self(NEXT_LAYER_ID.fetch_add(1, Ordering::Relaxed))
    }
}

impl CelId {
    pub fn next() -> Self {
        Self(NEXT_CEL_ID.fetch_add(1, Ordering::Relaxed))
    }
}
