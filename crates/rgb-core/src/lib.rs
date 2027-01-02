//! RGB Core Engine: colors, lighting effects, and profiles.
//!
//! This crate is pure logic (no I/O, no OS APIs) so it can be reused by the
//! GUI, the background service, and unit tests alike.

pub mod color;
pub mod effect;
pub mod ipc;
pub mod profile;

pub use color::RgbColor;
pub use effect::{
    EffectKind, EffectSpec, PhaseClock, render_effect, render_effect_into,
    render_effect_spatial_into,
};
pub use ipc::{IpcRequest, IpcResponse, PIPE_NAME};
pub use profile::Profile;