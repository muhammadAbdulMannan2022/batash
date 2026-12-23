//! Measurements for the Batash lab. Nothing in this crate modifies an image.

mod hash;
mod spectral;

pub use hash::sha256_hex;
pub use spectral::{SpectralSummary, luma_over_white, spectral_summary};
