use crate::command::Command;

/// A group of commands that form a single undoable action.
#[derive(Debug)]
pub struct Transaction {
    description: String,
    commands: Vec<Box<dyn Command>>,
}

impl Transaction {
    pub fn new(description: impl Into<String>) -> Self {
        Self {
            description: description.into(),
            commands: Vec::new(),
        }
    }

    pub fn description(&self) -> &str {
        &self.description
    }

    /// Add a command that has already been executed.
    pub fn push(&mut self, cmd: Box<dyn Command>) {
        self.commands.push(cmd);
    }

    /// Undo all commands in reverse order.
    pub fn undo(&mut self, data: &mut [u8]) {
        for cmd in self.commands.iter_mut().rev() {
            cmd.undo(data);
        }
    }

    /// Redo all commands in forward order.
    pub fn redo(&mut self, data: &mut [u8]) {
        for cmd in self.commands.iter_mut() {
            cmd.execute(data);
        }
    }

    pub fn memory_cost(&self) -> usize {
        self.commands.iter().map(|c| c.memory_cost()).sum()
    }

    pub fn is_empty(&self) -> bool {
        self.commands.is_empty()
    }
}
