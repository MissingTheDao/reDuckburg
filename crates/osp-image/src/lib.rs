//! A picture of the original program's 32-bit memory, and the conversion
//! between it and native typed structs.

mod declare;
mod dump;
mod image;
mod layout;

pub use declare::{check_fields, Coverage};
pub use dump::{Dump, DumpError, DumpHeader};
pub use image::{Image, ImageError, Region, RegionKind};
pub use layout::{Field, Id, LayoutError, Link, OrigLayout, Pending};
