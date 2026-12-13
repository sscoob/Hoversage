//! Per-frame UI animation state: bar tweening, hover fades, staggered reveal, color math.
use crate::types::AccountKey;
use crate::ui::renderer::UiAction;
use std::collections::HashMap;
use std::time::Instant;
use windows::Win32::Graphics::Direct2D::Common::D2D1_COLOR_F;

const BAR_ANIM_SECS: f32 = 0.8;
const HOVER_ANIM_SECS: f32 = 0.14;

pub fn ease_out_cubic(t: f32) -> f32 {
    let t = t.clamp(0.0, 1.0);
    1.0 - (1.0 - t).powi(3)
}

/// Staggered entrance progress for the `idx`-th block.
pub fn reveal(t: f32, idx: usize, reduced_motion: bool) -> f32 {
    if reduced_motion {
        1.0
    } else {
        ease_out_cubic((t - idx as f32 * 0.045) / 0.30)
    }
}

pub fn mix(a: D2D1_COLOR_F, b: D2D1_COLOR_F, t: f32) -> D2D1_COLOR_F {
    let t = t.clamp(0.0, 1.0);
    D2D1_COLOR_F {
        r: a.r + (b.r - a.r) * t,
        g: a.g + (b.g - a.g) * t,
        b: a.b + (b.b - a.b) * t,
        a: a.a + (b.a - a.a) * t,
    }
}

pub fn with_alpha(c: D2D1_COLOR_F, a: f32) -> D2D1_COLOR_F {
    D2D1_COLOR_F {
        a: c.a * a.clamp(0.0, 1.0),
        ..c
    }
}

/// The tweened value, snapped to the exact target once the animation is within float noise.
pub fn settle(tweened: f64, target: f64) -> f64 {
    if (tweened - target).abs() < 0.01 {
        target
    } else {
        tweened
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum HoverKey {
    Action(UiAction),
    Card(AccountKey),
}

struct BarAnim {
    from: f32,
    to: f32,
    start: Instant,
}

/// Per-frame animation memory: tweened bar fills (keyed by account + bar label) and hover fades.
#[derive(Default)]
pub struct AnimState {
    bars: HashMap<(AccountKey, String), BarAnim>,
    hover: HashMap<HoverKey, f32>,
    last: Option<Instant>,
    now: Option<Instant>,
    dt: f32,
    pub busy: bool,
}

impl AnimState {
    pub fn begin(&mut self, now: Instant) {
        // Cap dt so a frame after a long idle gap doesn't skip the whole fade.
        self.dt = self
            .last
            .map_or(0.0, |l| now.duration_since(l).as_secs_f32().min(0.035));
        self.last = Some(now);
        self.now = Some(now);
        self.busy = false;
    }

    pub fn hover(&mut self, key: HoverKey, on: bool, reduced_motion: bool) -> f32 {
        let target = if on { 1.0 } else { 0.0 };
        let v = self.hover.entry(key).or_insert(0.0);
        if reduced_motion {
            *v = target;
            return target;
        }
        let step = self.dt / HOVER_ANIM_SECS;
        *v = if *v < target {
            (*v + step).min(target)
        } else {
            (*v - step).max(target)
        };
        let v = *v;
        if v != target {
            self.busy = true;
        }
        v
    }

    /// Tweened bar fill in [0, 1]; starts from 0 the first time a bar is seen.
    pub fn bar(
        &mut self,
        account: AccountKey,
        label: &str,
        target: f32,
        reduced_motion: bool,
    ) -> f32 {
        let now = self.now.unwrap_or_else(Instant::now);
        let key = (account, label.to_owned());
        if reduced_motion {
            self.bars.insert(
                key,
                BarAnim {
                    from: target,
                    to: target,
                    start: now,
                },
            );
            return target;
        }
        let e = self.bars.entry(key).or_insert(BarAnim {
            from: 0.0,
            to: target,
            start: now,
        });
        let progress = |e: &BarAnim| now.duration_since(e.start).as_secs_f32() / BAR_ANIM_SECS;
        if (e.to - target).abs() > 1e-4 {
            let p = progress(e);
            e.from = if p >= 1.0 {
                e.to
            } else {
                e.from + (e.to - e.from) * ease_out_cubic(p)
            };
            e.to = target;
            e.start = now;
        }
        let p = progress(e);
        let v = if p >= 1.0 {
            e.to
        } else {
            e.from + (e.to - e.from) * ease_out_cubic(p)
        };
        if p < 1.0 && (e.to - e.from).abs() > 1e-4 {
            self.busy = true;
        }
        v
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn bars_tween_from_zero_and_settle() {
        let mut a = AnimState::default();
        let t0 = Instant::now();
        a.begin(t0);
        let key = AccountKey::from_key("claude");
        assert_eq!(a.bar(key, "5h Session", 0.6, false), 0.0);
        assert!(a.busy);
        a.begin(t0 + std::time::Duration::from_millis(400));
        let mid = a.bar(key, "5h Session", 0.6, false);
        assert!(mid > 0.0 && mid < 0.6);
        a.begin(t0 + std::time::Duration::from_secs(1));
        assert_eq!(a.bar(key, "5h Session", 0.6, false), 0.6);
        assert!(!a.busy);
        // Retarget starts from the current value, not from zero
        a.begin(t0 + std::time::Duration::from_millis(1100));
        assert_eq!(a.bar(key, "5h Session", 0.2, false), 0.6);
    }

    #[test]
    fn hover_fades_in_and_out() {
        let mut a = AnimState::default();
        let t0 = Instant::now();
        a.begin(t0);
        let key = HoverKey::Action(UiAction::TogglePercentDisplay);
        assert_eq!(a.hover(key, true, false), 0.0);
        let mut v = 0.0;
        for i in 1..=10 {
            a.begin(t0 + std::time::Duration::from_millis(16 * i));
            v = a.hover(key, true, false);
        }
        assert_eq!(v, 1.0);
        a.begin(t0 + std::time::Duration::from_millis(176));
        assert!(a.hover(key, false, false) < 1.0);
    }
}
