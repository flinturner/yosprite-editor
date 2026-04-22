use std::fmt::Debug;

/// A reversible operation on a byte buffer.
/// Commands are generic over the target data to avoid coupling to yoyopix-core.
/// The app layer passes the correct mutable reference.
pub trait Command: Debug + Send {
    /// Human-readable description for UI display.
    fn description(&self) -> &str;

    /// Execute the command forward (apply changes).
    fn execute(&mut self, data: &mut [u8]);

    /// Reverse the command (restore previous state).
    fn undo(&mut self, data: &mut [u8]);

    /// Estimated memory cost of stored undo data in bytes.
    fn memory_cost(&self) -> usize {
        0
    }
}
