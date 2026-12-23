//! Measurements for the Batash lab. Nothing in this crate modifies an image.

mod hash;
mod plane;
mod quality;
mod spectral;

pub use hash::sha256_hex;
pub use plane::Plane;
pub use quality::{Quality, SizeMismatch, compare, ms_ssim, ssim};
pub use spectral::{SpectralSummary, spectral_summary};
