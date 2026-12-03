//! Domain model and pure business rules shared by the scraper and the API.
//!
//! Nothing in this crate performs I/O, so every rule here is unit-tested
//! directly.

pub mod district;
pub mod hash;
pub mod model;
pub mod normalise;
pub mod relevance;

pub use model::{BodyType, Listing, ListingStatus, RawListing};
