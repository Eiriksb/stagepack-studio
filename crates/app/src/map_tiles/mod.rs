//! A background map's tiles, got online: where they come from ([`source`]), where they're kept
//! ([`cache`]), and who fetches them ([`fetcher`]). The engine never fetches a tile: it looks in
//! the talk's pack, its memory and the app's [`cache::DiskCache`], and the [`fetcher::Fetcher`]
//! puts what it fetches there and says so.

pub mod cache;
pub mod fetcher;
pub mod source;
