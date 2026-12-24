//! The files that pass between this computer and its phones (ADR 0027): what was offered, what became of it, and the connections the
//! bytes come over.
//!
//! - [`Book`]: every transfer, kept in one file of the data folder, so that a restart of the core goes on where it was. It answers the
//!   calls of clients and phones, and takes the connections phones make for a file ([`Book::serve`]). It never dials: a phone does,
//!   for both ways.
//! - [`Transfer`]: one of them, as the book keeps it and as each side may see it.
//! - [`Around`]: what the book needs of the core.
//!
//! The bytes and their messages are `mixdog-parcel`, the files at this end `mixdog-parcel-folder`.
//!
//! A phone holds a key, and everything it sends is a stranger's word all the same. A transfer goes by its phone and its id together,
//! so a phone that names another's id has named nothing. Every call answers the transfer as it stands, whether or not the call
//! changed it: one that comes twice, or too late, is no error.

mod book;
mod document;
mod ends;
mod serve;
mod transfer;

pub use book::Act;
pub use book::Around;
pub use book::Book;
pub use book::BookError;
pub use book::BookIn;
pub use book::MAX_NOTE_CHARS;
pub use book::MOST_OPEN;
pub use book::Offered;
pub use book::Options;
pub use serve::Line;
pub use transfer::Transfer;
