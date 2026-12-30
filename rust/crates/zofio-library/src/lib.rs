//! The music library: finding songs in folders, reading their tags, and storing the result.

mod scan;
mod store;

pub use scan::{Problem, Scan, scan, scan_files};
pub use store::{FileStamp, IndexedTrack, Store, StoreError};
