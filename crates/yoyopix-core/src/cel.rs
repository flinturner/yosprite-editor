use std::sync::Arc;
use std::sync::RwLock;
use crate::image::Image;
use crate::types::{CelId, FrameIndex, Point};

/// Shared reference to an image (for linked cels)
pub type ImageRef = Arc<RwLock<Image>>;

/// A cel links a specific image to a layer at a specific frame.
/// Multiple cels can share the same ImageRef (linked cels).
#[derive(Clone, Debug)]
pub struct Cel {
    pub id: CelId,
    pub frame: FrameIndex,
    pub position: Point,
    pub opacity: u8,
    pub image: ImageRef,
}

impl Cel {
    /// Create a new cel with its own image.
    pub fn new(frame: FrameIndex, image: Image) -> Self {
        Self {
            id: CelId::next(),
            frame,
            position: Point::default(),
            opacity: 255,
            image: Arc::new(RwLock::new(image)),
        }
    }

    /// Create a new cel with a shared image reference (linked cel).
    pub fn new_linked(frame: FrameIndex, image: ImageRef) -> Self {
        Self {
            id: CelId::next(),
            frame,
            position: Point::default(),
            opacity: 255,
            image,
        }
    }

    /// Returns true if this cel shares its image with another cel.
    pub fn is_linked_to(&self, other: &Cel) -> bool {
        Arc::ptr_eq(&self.image, &other.image)
    }
}
