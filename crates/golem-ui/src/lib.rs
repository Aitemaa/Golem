//! `golem-ui`: shared pure-Rust `tiny-skia` + embedded Archivo UI renderer and state machine.

pub mod canvas;
pub mod render;
pub mod state;

pub use canvas::Fonts;
pub use render::{DEFAULT_HEIGHT, DEFAULT_WIDTH, render_to_png, render_ui};
pub use state::{CaptureKind, HitId, UiState};
