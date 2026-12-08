//! Local-only bibliography. Mount `router(store)` INSIDE the existing owner/Origin guard.
//! No route accepts chat text, model writes, peer requests, or arbitrary source URLs.
//! Storage uses a versioned, typed JSON snapshot with OS locking, atomic rename and fsync.
//! One snapshot is deliberately simple for Phase 1; no PDF bytes are stored here.
mod arxiv_metadata;
pub mod chat_adapter;
mod crossref;
mod openalex;
pub mod references;
mod routes;
mod store;
pub mod sync;

pub use routes::router;
pub use store::*;
