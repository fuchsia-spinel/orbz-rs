//! Std-only 2D graphics for the Orbz port: image decoders, bitmap fonts, a software surface.

pub mod bmp;
pub mod font;
pub mod image;
pub mod inflate;
pub mod jpeg;
pub mod png;
pub mod surface;

pub use font::Font;
pub use image::{decode, Image, ImageError};
pub use surface::{Color, Rect, Surface};
