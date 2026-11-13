//! Audio for the Orbz port: a pure-Rust Ogg Vorbis decoder, a software mixer and a device backend.

pub mod device;
pub mod mixer;
pub mod vorbis;

pub use device::Audio;
pub use mixer::{distance_gain, Handle, Listener, Mixer, Spatial, VoiceSpec, CHANNEL_TYPES, OUT_RATE};
pub use vorbis::Pcm;
