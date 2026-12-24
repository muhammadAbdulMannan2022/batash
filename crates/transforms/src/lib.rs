//! Deterministic operations on images. Source files are never modified.

mod container;
mod decode;
mod exif;
mod hidden;
mod origin;
mod strip;
mod transform;

pub use container::{Format, Part, PartKind, ScanError, scan, scan_up_to};
pub use decode::decode;
pub use exif::{ExifSummary, exif_summary};
pub use hidden::{Hidden, HiddenKind, Record, find_hidden, identify, records};
pub use origin::{OriginClaims, origin_claims};
pub use strip::{StripError, StripOutcome, strip_bytes, strip_where, write_new};
pub use transform::{QualityReference, Transform, TransformError, Transformed, flatten};
