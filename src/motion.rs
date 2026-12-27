use crate::glass::RESTING_AIM;
use crate::layout::Bounds;
use dynamics::{kick, step, try_stop, DynamicsDef, DynamicsPrecision, DynamicsState};

pub const AIM_DEF: DynamicsDef = DynamicsDef {
    frequency: 3.6,
    damping: 0.84,
    response: 0.55,
};

pub const AIM_PREC: DynamicsPrecision = DynamicsPrecision {
    maximum_error: 0.002,
};

pub const BOUNDS_DEF: DynamicsDef = DynamicsDef {
    frequency: 4.8,
    damping: 0.88,
    response: 0.65,
};

pub const BOUNDS_PREC: DynamicsPrecision = DynamicsPrecision {
    maximum_error: 0.35,
};

pub struct AimSpring {
    axes: [DynamicsState; 3],
    target: [f64; 3],
}

impl AimSpring {
    pub fn new(initial: [f32; 4]) -> Self {
        let target = [initial[0] as f64, initial[1] as f64, initial[2] as f64];
        Self {
            axes: [
                DynamicsState { value: target[0], velocity: 0.0 },
                DynamicsState { value: target[1], velocity: 0.0 },
                DynamicsState { value: target[2], velocity: 0.0 },
            ],
            target,
        }
    }

    pub fn snap(&mut self, aim: [f32; 4]) -> [f32; 4] {
        for i in 0..3 {
            let v = aim[i] as f64;
            self.axes[i] = DynamicsState { value: v, velocity: 0.0 };
            self.target[i] = v;
        }
        self.current_aim()
    }

    pub fn set_target(&mut self, next: [f32; 4]) {
        for i in 0..3 {
            let t = next[i] as f64;
            let delta = t - self.target[i];
            self.axes[i] = kick(self.axes[i], delta, AIM_DEF);
            self.target[i] = t;
        }
    }

    pub fn advance(&mut self, dt: f64) -> ([f32; 4], bool) {
        let mut all_stopped = true;
        for i in 0..3 {
            let target_state = DynamicsState { value: self.target[i], velocity: 0.0 };
            self.axes[i] = step(target_state, self.axes[i], AIM_DEF, dt);
            let (st, snapped) = try_stop(self.axes[i], self.target[i], AIM_DEF, AIM_PREC);
            if st {
                self.axes[i] = snapped;
            }
            all_stopped &= st;
        }
        (self.current_aim(), all_stopped)
    }

    pub fn current_aim(&self) -> [f32; 4] {
        let ax = self.axes[0].value;
        let ay = self.axes[1].value;
        let len = ax.hypot(ay);
        let (nx, ny) = if len > 1e-4 {
            (ax / len, ay / len)
        } else {
            (RESTING_AIM[0] as f64, RESTING_AIM[1] as f64)
        };
        let mix = self.axes[2].value.clamp(0.0, 1.0);
        [nx as f32, ny as f32, mix as f32, 0.0]
    }
}

pub struct BoundsSpring {
    axes: [DynamicsState; 4],
    target: Bounds,
    initialized: bool,
}

impl BoundsSpring {
    pub fn new() -> Self {
        Self {
            axes: [DynamicsState::default(); 4],
            target: Bounds { left: 0, top: 0, right: 0, bottom: 0 },
            initialized: false,
        }
    }

    pub fn reset(&mut self) {
        self.initialized = false;
    }

    pub fn set_target(&mut self, next: Bounds, allow_animate: bool) -> (Bounds, bool) {
        if !self.initialized
            || !allow_animate
            || (next.left - self.target.left).abs() > 48
            || (next.top - self.target.top).abs() > 48
        {
            let vals = [next.left, next.top, next.width(), next.height()];
            for i in 0..4 {
                self.axes[i] = DynamicsState { value: vals[i] as f64, velocity: 0.0 };
            }
            self.target = next;
            self.initialized = true;
            return (next, false);
        }

        let old_vals = [self.target.left, self.target.top, self.target.width(), self.target.height()];
        let new_vals = [next.left, next.top, next.width(), next.height()];
        for i in 0..4 {
            let delta = (new_vals[i] - old_vals[i]) as f64;
            self.axes[i] = kick(self.axes[i], delta, BOUNDS_DEF);
        }
        self.target = next;
        (self.rounded_bounds(), true)
    }

    pub fn advance(&mut self, dt: f64) -> (Bounds, bool) {
        let targets = [
            self.target.left as f64,
            self.target.top as f64,
            self.target.width() as f64,
            self.target.height() as f64,
        ];
        let mut all_stopped = true;
        for i in 0..4 {
            let input = DynamicsState { value: targets[i], velocity: 0.0 };
            self.axes[i] = step(input, self.axes[i], BOUNDS_DEF, dt);
            let (st, snapped) = try_stop(self.axes[i], targets[i], BOUNDS_DEF, BOUNDS_PREC);
            if st {
                self.axes[i] = snapped;
            }
            all_stopped &= st;
        }
        if all_stopped {
            (self.target, true)
        } else {
            (self.rounded_bounds(), false)
        }
    }

    fn rounded_bounds(&self) -> Bounds {
        let l = self.axes[0].value.round() as i32;
        let t = self.axes[1].value.round() as i32;
        let w = self.axes[2].value.round().max(1.0) as i32;
        let h = self.axes[3].value.round().max(1.0) as i32;
        Bounds { left: l, top: t, right: l + w, bottom: t + h }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn aim_spring_converges_and_stops_cleanly() {
        let mut s = AimSpring::new(RESTING_AIM);
        let goal = [0.7071f32, -0.7071, 0.55, 0.0];
        s.set_target(goal);

        let (first, first_stopped) = s.advance(1.0 / 60.0);
        assert!(!first_stopped);
        assert!(first[0] > RESTING_AIM[0]);
        assert!((first[0].hypot(first[1]) - 1.0).abs() < 1e-4);

        let mut stopped = false;
        let mut final_aim = first;
        for _ in 1..90 {
            let (aim, st) = s.advance(1.0 / 60.0);
            assert!((aim[0].hypot(aim[1]) - 1.0).abs() < 1e-4);
            final_aim = aim;
            if st {
                stopped = true;
                break;
            }
        }
        assert!(stopped);
        assert!((final_aim[0] - goal[0]).abs() < 1e-3);
        assert!((final_aim[1] - goal[1]).abs() < 1e-3);
        assert!((final_aim[2] - goal[2]).abs() < 1e-3);
    }

    #[test]
    fn bounds_spring_snaps_on_relocate_and_morphs_on_grow() {
        let mut b = BoundsSpring::new();
        let start = Bounds { left: 100, top: 200, right: 520, bottom: 320 };
        let (cur, should_run) = b.set_target(start, true);
        assert!(!should_run);
        assert_eq!(cur, start);

        let far = Bounds { left: 400, top: 200, right: 820, bottom: 320 };
        let (cur, should_run) = b.set_target(far, true);
        assert!(!should_run);
        assert_eq!(cur, far);

        let grown = Bounds { left: 400, top: 200, right: 820, bottom: 460 };
        let (_cur, should_run) = b.set_target(grown, true);
        assert!(should_run);

        let mut stopped = false;
        let mut last = far;
        for _ in 0..90 {
            let (next, st) = b.advance(1.0 / 60.0);
            assert!(next.width() > 0 && next.height() > 0);
            last = next;
            if st {
                stopped = true;
                break;
            }
        }
        assert!(stopped);
        assert_eq!(last, grown);
    }
}
