//! foss-daw's design layer.
//!
//! The app's views never use egui's own look directly. They use the components here, which
//! take every color and size from the [`Theme`]. So restyling the app means changing this
//! crate (or a theme file), not the views.
//!
//! This crate knows nothing about audio or projects: it's only "how things look and feel".

pub mod anim;
pub mod fonts;
pub mod gradient;
pub mod level;
mod theme;
mod timeline;
pub mod widgets;

pub use theme::{Colors, Sizes, Theme};
pub use timeline::{MAX_PIXELS_PER_BEAT, MIN_PIXELS_PER_BEAT, TimelineView};
