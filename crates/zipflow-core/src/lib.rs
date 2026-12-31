//! ZipFlow core: format detection, safe streaming extraction/creation, and preview.
//!
//! This crate has no UI dependencies and is safe to use from a background thread.

pub mod create;
pub mod encoding;
pub mod error;
pub mod extract;
pub mod format;
pub mod list;
pub mod preview;
pub mod security;
pub mod utils;

pub use create::{create_archive, CompressionLevel};
pub use encoding::{decode_zip_name, detect_zip_encoding};
pub use error::{Error, Result};
pub use extract::{extract_archive, ExtractOptions, ExtractReport, Progress};
pub use format::{ArchiveFormat, detect_format};
pub use list::{ArchiveEntry, ArchiveInfo, list_archive};
pub use preview::{Preview, preview_entry};
pub use security::{safe_join, SecurityLimits};
