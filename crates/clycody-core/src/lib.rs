//! clycody-core: text buffers, document versions, undo groups, cursors and folding.
//!
//! Pure Rust — no tokio, no terminal, no LSP. Everything here is unit-testable
//! in milliseconds. Positions are **char indices** into the document (ropey's
//! native unit); line/column pairs are 0-based and also counted in chars.

pub mod bracket;
pub mod buffer;
pub mod cursor;
pub mod edit;
pub mod fold;
pub mod indent;
pub mod ops;
pub mod pairs;
pub mod patch;

pub use buffer::{BufferError, DocId, DocVersion, DocumentBuffer, LineEnding};
pub use cursor::Selection;
pub use edit::{CharRange, Edit, EditSource};
