//! lectern-core: block index, windows, incremental updates and the
//! protocol for the Lectern Markdown reader. See SPECIFICATION.md.

pub mod api;
pub mod corpus;
pub mod doc;
pub mod error;
pub mod ffi;
pub mod image;
pub mod mmap;
pub mod render;
pub mod rpc;
pub mod scan;
pub mod seen;

pub use doc::{Anchor, Block, ChangeSet, Doc, OpenOptions};
pub use error::{Error, Result};
