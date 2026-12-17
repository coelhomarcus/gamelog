//! The box of a game in three dimensions. GPUI only draws flat images, so the box is drawn here,
//! pixel by pixel, into one: `case.rs` says what it is made of and `solid.rs` shows it from any side.

mod case;
mod solid;
mod texture;

pub use case::{Case, Recipe, build};
pub use solid::{Lens, MAX_PITCH, Pose, View, draw};
