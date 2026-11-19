//! Pure types and parsers: input read without the daemon or the interface.
//!
//! A `.torrent` file, a magnet link, and the file tree both dialogs draw are all
//! read here, so the add dialog can show what a torrent carries before anything
//! is uploaded (FR-075, FR-076, FR-083, FR-097). Nothing in this module names
//! the transport, the disk, the platform, or the interface.

pub mod bencode;
pub mod magnet;
pub mod metainfo;
pub mod tree;
