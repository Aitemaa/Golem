//! Safety ledger guaranteeing that every virtually pressed key or mouse button is released
//! on stop, pause, focus loss, Panic Stop, or application exit.

use crate::input::InputCode;

#[derive(Debug, Default, Clone)]
pub struct HeldInputLedger {
    held: Vec<InputCode>,
}

impl HeldInputLedger {
    pub const fn new() -> Self {
        Self { held: Vec::new() }
    }

    /// Records a virtual key/button press. Returns `true` if the OS should emit a `Down` event
    /// (prevents redundant duplicate `Down` emissions).
    pub fn mark_down(&mut self, code: InputCode) -> bool {
        if self.held.contains(&code) {
            return false;
        }
        self.held.push(code);
        true
    }

    /// Records a virtual key/button release. Returns `true` if it was held and should emit `Up`.
    pub fn mark_up(&mut self, code: InputCode) -> bool {
        if let Some(idx) = self.held.iter().position(|&c| c == code) {
            self.held.swap_remove(idx);
            true
        } else {
            false
        }
    }

    pub fn is_held(&self, code: InputCode) -> bool {
        self.held.contains(&code)
    }

    pub fn held_count(&self) -> usize {
        self.held.len()
    }

    /// Drains all currently held inputs in reverse press order so the engine releases every one.
    pub fn release_all(&mut self) -> Vec<InputCode> {
        let mut out = Vec::with_capacity(self.held.len());
        while let Some(code) = self.held.pop() {
            out.push(code);
        }
        out
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn ledger_deduplicates_and_releases_every_held_input() {
        let mut ledger = HeldInputLedger::new();
        assert!(ledger.mark_down(InputCode::W));
        assert!(!ledger.mark_down(InputCode::W));
        assert!(ledger.mark_down(InputCode::Lmb));
        assert_eq!(ledger.held_count(), 2);

        let released = ledger.release_all();
        assert_eq!(released, vec![InputCode::Lmb, InputCode::W]);
        assert_eq!(ledger.held_count(), 0);
        assert!(!ledger.mark_up(InputCode::W));
    }
}
