//! Deterministic operations on images. Source files are never modified.

mod container;
mod exif;
mod origin;
mod strip;
mod transform;

pub use container::{Format, Part, PartKind, ScanError, scan};
pub use exif::{ExifSummary, exif_summary};
pub use origin::{OriginClaims, origin_claims};
pub use strip::{StripError, StripOutcome, strip_bytes, write_new};
pub use transform::{QualityReference, Transform, TransformError, Transformed, flatten};
