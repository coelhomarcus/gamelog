//! The box of a game in three dimensions. GPUI only draws flat images, so the box is drawn here,
//! pixel by pixel, into one: `case.rs` says what it is made of, `parts.rs` what it comes apart in when
//! it opens and `solid.rs` shows it from any side.

mod cartridge;
mod case;
mod parts;
mod solid;
mod texture;

pub use case::{Case, Recipe, build};
pub use solid::{Hits, Inspection, Lens, MAX_PITCH, Pose, Rotation, View, frame};
