//! The ends of a transfer on a computer (ADR 0027): [`FileSource`], a file that is sent, and [`FolderStore`], a folder that files
//! are received into. The messages and the driver around them are `mixdog-parcel`.
//!
//! Every call blocks. The transfer makes them on the thread of its `Worker`, which hands out no proof of a lane, so they go
//! through [`mixdog_fsio::Unlaned`]. Opening a source or a store blocks as well, and that is on the caller's thread.

mod mark;
mod source;
mod store;

pub use source::FileSource;
pub use store::FolderStore;
