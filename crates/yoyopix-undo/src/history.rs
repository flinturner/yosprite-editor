use crate::transaction::Transaction;

/// Manages undo/redo stacks of transactions.
pub struct History {
    undo_stack: Vec<Transaction>,
    redo_stack: Vec<Transaction>,
    max_memory: usize,
    current_memory: usize,
}

impl std::fmt::Debug for History {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("History")
            .field("undo_depth", &self.undo_stack.len())
            .field("redo_depth", &self.redo_stack.len())
            .field("current_memory", &self.current_memory)
            .finish()
    }
}

impl History {
    pub fn new(max_memory: usize) -> Self {
        Self {
            undo_stack: Vec::new(),
            redo_stack: Vec::new(),
            max_memory,
            current_memory: 0,
        }
    }

    /// Push a committed transaction onto the undo stack.
    /// Clears the redo stack (new branch of history).
    pub fn push(&mut self, transaction: Transaction) {
        if transaction.is_empty() {
            return;
        }
        self.current_memory += transaction.memory_cost();
        self.redo_stack.clear();
        self.undo_stack.push(transaction);
        self.trim_oldest();
    }

    /// Undo the most recent transaction.
    pub fn undo(&mut self, data: &mut [u8]) -> bool {
        if let Some(mut tx) = self.undo_stack.pop() {
            self.current_memory -= tx.memory_cost();
            tx.undo(data);
            self.redo_stack.push(tx);
            true
        } else {
            false
        }
    }

    /// Redo the most recently undone transaction.
    pub fn redo(&mut self, data: &mut [u8]) -> bool {
        if let Some(mut tx) = self.redo_stack.pop() {
            tx.redo(data);
            self.current_memory += tx.memory_cost();
            self.undo_stack.push(tx);
            true
        } else {
            false
        }
    }

    pub fn can_undo(&self) -> bool {
        !self.undo_stack.is_empty()
    }

    pub fn can_redo(&self) -> bool {
        !self.redo_stack.is_empty()
    }

    pub fn undo_description(&self) -> Option<&str> {
        self.undo_stack.last().map(|tx| tx.description())
    }

    pub fn redo_description(&self) -> Option<&str> {
        self.redo_stack.last().map(|tx| tx.description())
    }

    pub fn clear(&mut self) {
        self.undo_stack.clear();
        self.redo_stack.clear();
        self.current_memory = 0;
    }

    fn trim_oldest(&mut self) {
        while self.current_memory > self.max_memory && self.undo_stack.len() > 1 {
            if let Some(removed) = self.undo_stack.first() {
                self.current_memory -= removed.memory_cost();
            }
            self.undo_stack.remove(0);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::command::Command;

    #[derive(Debug)]
    struct SetByteCmd {
        offset: usize,
        old_val: u8,
        new_val: u8,
    }

    impl Command for SetByteCmd {
        fn description(&self) -> &str { "Set byte" }
        fn execute(&mut self, data: &mut [u8]) {
            self.old_val = data[self.offset];
            data[self.offset] = self.new_val;
        }
        fn undo(&mut self, data: &mut [u8]) {
            data[self.offset] = self.old_val;
        }
        fn memory_cost(&self) -> usize { 2 }
    }

    #[test]
    fn undo_redo_basic() {
        let mut data = vec![0u8; 4];
        let mut history = History::new(1024);

        // Set byte 0 to 42
        let mut tx = Transaction::new("paint");
        let mut cmd = SetByteCmd { offset: 0, old_val: 0, new_val: 42 };
        cmd.execute(&mut data);
        tx.push(Box::new(cmd));
        history.push(tx);
        assert_eq!(data[0], 42);

        // Undo
        assert!(history.undo(&mut data));
        assert_eq!(data[0], 0);

        // Redo
        assert!(history.redo(&mut data));
        assert_eq!(data[0], 42);
    }

    #[test]
    fn redo_cleared_on_new_action() {
        let mut data = vec![0u8; 4];
        let mut history = History::new(1024);

        let mut tx = Transaction::new("a");
        let mut cmd = SetByteCmd { offset: 0, old_val: 0, new_val: 1 };
        cmd.execute(&mut data);
        tx.push(Box::new(cmd));
        history.push(tx);

        history.undo(&mut data);
        assert!(history.can_redo());

        // New action clears redo
        let mut tx2 = Transaction::new("b");
        let mut cmd2 = SetByteCmd { offset: 0, old_val: 0, new_val: 2 };
        cmd2.execute(&mut data);
        tx2.push(Box::new(cmd2));
        history.push(tx2);
        assert!(!history.can_redo());
    }
}
