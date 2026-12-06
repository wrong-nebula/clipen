//! O(1) Copy-on-Write (`Arc<Document>`) transactional session for `tx` MCP/CLI operations.

use std::collections::BTreeMap;
use std::fmt;
use std::sync::Arc;

use crate::document::Document;

/// Errors returned by [`Session`] transactional operations.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum SessionError {
    CheckpointNotFound(String),
    NothingToUndo,
    NothingToRedo,
}

impl fmt::Display for SessionError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::CheckpointNotFound(tag) => write!(f, "checkpoint not found: {tag}"),
            Self::NothingToUndo => f.write_str("nothing to undo"),
            Self::NothingToRedo => f.write_str("nothing to redo"),
        }
    }
}

impl std::error::Error for SessionError {}

/// O(1) Copy-on-Write transactional state container (matches Forma/Rootcause `tx`).
#[derive(Debug, Clone)]
pub struct Session {
    current: Arc<Document>,
    undo_stack: Vec<Arc<Document>>,
    redo_stack: Vec<Arc<Document>>,
    checkpoints: BTreeMap<String, Arc<Document>>,
}

impl Default for Session {
    fn default() -> Self {
        Self::new()
    }
}

impl Session {
    pub fn new() -> Self {
        Self {
            current: Arc::new(Document::default()),
            undo_stack: Vec::new(),
            redo_stack: Vec::new(),
            checkpoints: BTreeMap::new(),
        }
    }

    pub fn current(&self) -> &Document {
        &self.current
    }

    pub fn current_arc(&self) -> Arc<Document> {
        Arc::clone(&self.current)
    }

    /// Commit a new document state, pushing the previous `Arc` onto the undo stack in O(1).
    pub fn commit(&mut self, next: Document) {
        self.undo_stack.push(Arc::clone(&self.current));
        self.redo_stack.clear();
        self.current = Arc::new(next);
    }

    /// Save an O(1) named checkpoint snapshot.
    pub fn checkpoint(&mut self, tag: impl Into<String>) {
        self.checkpoints.insert(tag.into(), Arc::clone(&self.current));
    }

    /// Roll back to a named checkpoint in O(1).
    pub fn rollback(&mut self, tag: &str) -> Result<(), SessionError> {
        let Some(snap) = self.checkpoints.get(tag) else {
            return Err(SessionError::CheckpointNotFound(tag.to_owned()));
        };
        self.undo_stack.push(Arc::clone(&self.current));
        self.redo_stack.clear();
        self.current = Arc::clone(snap);
        Ok(())
    }

    pub fn undo(&mut self) -> Result<(), SessionError> {
        let Some(prev) = self.undo_stack.pop() else {
            return Err(SessionError::NothingToUndo);
        };
        self.redo_stack.push(Arc::clone(&self.current));
        self.current = prev;
        Ok(())
    }

    pub fn redo(&mut self) -> Result<(), SessionError> {
        let Some(next) = self.redo_stack.pop() else {
            return Err(SessionError::NothingToRedo);
        };
        self.undo_stack.push(Arc::clone(&self.current));
        self.current = next;
        Ok(())
    }

    pub fn reset(&mut self) {
        self.undo_stack.push(Arc::clone(&self.current));
        self.redo_stack.clear();
        self.current = Arc::new(Document::default());
    }

    pub fn checkpoint_names(&self) -> Vec<String> {
        self.checkpoints.keys().cloned().collect()
    }

    pub fn status_line(&self) -> String {
        format!(
            "shapes={} undo={} redo={} checkpoints=[{}]",
            self.current.shapes.len(),
            self.undo_stack.len(),
            self.redo_stack.len(),
            self.checkpoint_names().join(",")
        )
    }
}
