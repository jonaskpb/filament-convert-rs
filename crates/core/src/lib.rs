//! Two-way conversion between Bambu Studio and PrusaSlicer filament profiles.
//!
//! The pipeline is [`parse`] → [`resolve`] → [`convert`] → [`export`]. Nothing
//! here touches a browser API, so all of it runs under plain `cargo test`.

mod convert;
mod export;
mod gcode;
mod material;
mod parse;
mod profile;

pub use convert::{
    BAMBU_PRINTERS, Converted, Field, Firmware, Flow, Group, Options, Origin, convert,
};
pub use export::{Export, export, render};
pub use parse::parse;
pub use profile::{Format, Profile, resolve};
