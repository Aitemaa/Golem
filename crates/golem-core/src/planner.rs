//! Deterministic macro execution planner & lightweight xorshift64 jitter generator.

use crate::input::InputCode;
use crate::model::{MacroKind, Step};

/// Lightweight deterministic PRNG for optional humanize jitter (zero dependencies).
#[derive(Debug, Clone, Copy)]
pub struct JitterRng {
    state: u64,
}

impl JitterRng {
    pub const fn new(seed: u64) -> Self {
        Self {
            state: if seed == 0 {
                0x9E37_79B9_7F4A_7C15
            } else {
                seed
            },
        }
    }

    pub fn next_u64(&mut self) -> u64 {
        let mut x = self.state;
        x ^= x >> 12;
        x ^= x << 25;
        x ^= x >> 27;
        self.state = x;
        x.wrapping_mul(0x2545_F491_4F6C_DD1D)
    }

    /// Returns `base_ms` perturbed uniformly within `[-jitter_ms, +jitter_ms]`, clamped to `>= 1`.
    pub fn apply_jitter(&mut self, base_ms: u32, jitter_ms: u32) -> u32 {
        if jitter_ms == 0 {
            return base_ms.max(1);
        }
        let span = u64::from(jitter_ms) * 2 + 1;
        let offset = (self.next_u64() % span) as i64 - i64::from(jitter_ms);
        let result = (i64::from(base_ms) + offset).max(1);
        result as u32
    }
}

/// Low-level atomic action emitted by a compiled macro schedule.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ExecOp {
    Down(InputCode),
    Up(InputCode),
    MoveRel {
        dx: i32,
        dy: i32,
    },
    Scroll {
        delta: i32,
    },
    Wait {
        ms: u32,
        jitter_ms: u32,
    },
    /// Signals one completed hit/cycle for UI counters.
    CountHit,
}

/// Compiles any `MacroKind` into a flat, deterministic sequence of atomic operations per cycle.
pub fn compile_cycle(kind: &MacroKind) -> Vec<ExecOp> {
    match kind {
        MacroKind::Repeat {
            input,
            interval_ms,
            hold_ms,
            jitter_ms,
            ..
        } => {
            let hold = (*hold_ms).clamp(5, (*interval_ms).saturating_sub(1).max(5));
            let rest = interval_ms.saturating_sub(hold).max(1);
            vec![
                ExecOp::Down(*input),
                ExecOp::Wait {
                    ms: hold,
                    jitter_ms: 0,
                },
                ExecOp::Up(*input),
                ExecOp::CountHit,
                ExecOp::Wait {
                    ms: rest,
                    jitter_ms: *jitter_ms,
                },
            ]
        }
        MacroKind::ToggleHold { input } => vec![ExecOp::Down(*input), ExecOp::CountHit],
        MacroKind::Sequence { steps, .. } => {
            let mut ops = Vec::with_capacity(steps.len() * 2 + 1);
            for step in steps {
                match *step {
                    Step::Tap { input, hold_ms } => {
                        ops.push(ExecOp::Down(input));
                        ops.push(ExecOp::Wait {
                            ms: hold_ms.max(5),
                            jitter_ms: 0,
                        });
                        ops.push(ExecOp::Up(input));
                    }
                    Step::Down(input) => ops.push(ExecOp::Down(input)),
                    Step::Up(input) => ops.push(ExecOp::Up(input)),
                    Step::Wait { ms, jitter_ms } => ops.push(ExecOp::Wait { ms, jitter_ms }),
                    Step::MoveRel { dx, dy } => ops.push(ExecOp::MoveRel { dx, dy }),
                    Step::Scroll { delta } => ops.push(ExecOp::Scroll { delta }),
                }
            }
            ops.push(ExecOp::CountHit);
            ops
        }
    }
}

/// Returns how many times a compiled cycle should run (`None` = infinite, `Some(n)` = finite).
pub const fn cycle_limit(kind: &MacroKind) -> Option<u32> {
    match *kind {
        MacroKind::Repeat { repeat_count, .. } | MacroKind::Sequence { repeat_count, .. } => {
            if repeat_count == 0 {
                None
            } else {
                Some(repeat_count)
            }
        }
        // ToggleHold emits Down once and stays held until stopped.
        MacroKind::ToggleHold { .. } => Some(1),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn jitter_stays_within_bounds() {
        let mut rng = JitterRng::new(42);
        for _ in 0..500 {
            let v = rng.apply_jitter(625, 25);
            assert!((600..=650).contains(&v), "out of bounds: {v}");
        }
        assert_eq!(rng.apply_jitter(625, 0), 625);
    }

    #[test]
    fn repeat_cycle_preserves_total_interval() {
        let kind = MacroKind::Repeat {
            input: InputCode::Lmb,
            interval_ms: 625,
            hold_ms: 25,
            jitter_ms: 20,
            repeat_count: 0,
        };
        let ops = compile_cycle(&kind);
        assert_eq!(ops[0], ExecOp::Down(InputCode::Lmb));
        assert_eq!(
            ops[1],
            ExecOp::Wait {
                ms: 25,
                jitter_ms: 0
            }
        );
        assert_eq!(ops[2], ExecOp::Up(InputCode::Lmb));
        assert_eq!(ops[3], ExecOp::CountHit);
        assert_eq!(
            ops[4],
            ExecOp::Wait {
                ms: 600,
                jitter_ms: 20
            }
        );
        assert_eq!(cycle_limit(&kind), None);
    }
}
