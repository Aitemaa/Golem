//! `golem-core`: zero-dependency domain model, canonical input mappings, safety ledger,
//! deterministic execution planner, config persistence, and K·A·R·E·L·I design tokens.

pub mod input;
pub mod model;
pub mod planner;
pub mod safety;
pub mod storage;
pub mod theme;

pub use input::InputCode;
pub use model::{AppConfig, MacroDef, MacroKind, Profile, Step, TriggerMode};
pub use planner::{ExecOp, JitterRng, compile_cycle, cycle_limit};
pub use safety::HeldInputLedger;
pub use theme::{Palette, Rgba, ThemeMode};
