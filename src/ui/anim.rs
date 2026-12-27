//! Per-frame UI animation state: bar tweening, hover fades, staggered reveal, color math.
use crate::types::AccountKey;
use crate::ui::renderer::UiAction;
use std::collections::HashMap;
use std::time::Instant;
use windows::Win32::Graphics::Direct2D::Common::D2D1_COLOR_F;

const BAR_ANIM_SECS: f32 = 0.72;
const HOVER_ANIM_SECS: f32 = 0.14;

fn clamp01(t: f32) -> f32 {
    if t.is_nan() {
        0.0
    } else {
        t.clamp(0.0, 1.0)
    }
}

pub fn ease_out_cubic(t: f32) -> f32 {
    let t = clamp01(t);
    1.0 - (1.0 - t).powi(3)
}

pub fn ease_out_quint(t: f32) -> f32 {
    let t = clamp01(t);
    1.0 - (1.0 - t).powi(5)
}

/// Smooth envelope in [0, 1] for a toast/flash lasting `duration` seconds:
/// slides/fades in over `0.18s`, holds, and fades out cleanly over the last `0.28s`.
pub fn flash_envelope(elapsed: f32, duration: f32, reduced_motion: bool) -> (f32, f32) {
    if !elapsed.is_finite() || !duration.is_finite() || duration <= 0.0 || elapsed < 0.0 || elapsed >= duration {
        return (0.0, 0.0);
    }
    if reduced_motion {
        return (1.0, 0.0);
    }
    let fade_in = ease_out_cubic(elapsed / 0.18);
    let fade_out = ease_out_cubic((duration - elapsed) / 0.28);
    let alpha = clamp01(fade_in.min(fade_out));
    let slide_y = (1.0 - fade_in) * 5.0;
    (alpha, slide_y)
}

/// Exponentially damped spring-like follow that settles cleanly to `target`.
pub fn damp(current: f32, target: f32, speed: f32, dt: f32, epsilon: f32) -> (f32, bool) {
    if !target.is_finite() {
        return (if current.is_finite() { current } else { 0.0 }, false);
    }
    if !current.is_finite() || !speed.is_finite() || speed <= 0.0 || dt.is_nan() {
        return (target, false);
    }
    if dt.is_infinite() && dt > 0.0 {
        return (target, false);
    }
    let dt = dt.max(0.0);
    let base_eps = if epsilon.is_finite() && epsilon > 0.0 {
        epsilon
    } else {
        0.0
    };
    // Scale threshold with magnitude so large f32 values (e.g. token counts) cannot stall on 1-ULP rounding.
    let eff_eps = base_eps.max(current.abs().max(target.abs()) * 1e-5);
    let diff = target - current;
    if diff.abs() <= eff_eps {
        return (target, false);
    }
    let factor = 1.0 - (-speed * dt).exp();
    let next = current + diff * factor;
    if !next.is_finite()
        || (dt > 0.0 && factor > 0.0 && next.to_bits() == current.to_bits())
        || (target - next).abs() <= eff_eps
    {
        (target, false)
    } else {
        (next, true)
    }
}

/// Staggered entrance progress for the `idx`-th block.
pub fn reveal(t: f32, idx: usize, reduced_motion: bool) -> f32 {
    if reduced_motion || t.is_nan() {
        1.0
    } else {
        ease_out_cubic((t - idx as f32 * 0.045) / 0.30)
    }
}

pub fn mix(a: D2D1_COLOR_F, b: D2D1_COLOR_F, t: f32) -> D2D1_COLOR_F {
    let t = clamp01(t);
    D2D1_COLOR_F {
        r: a.r + (b.r - a.r) * t,
        g: a.g + (b.g - a.g) * t,
        b: a.b + (b.b - a.b) * t,
        a: a.a + (b.a - a.a) * t,
    }
}

pub fn with_alpha(c: D2D1_COLOR_F, a: f32) -> D2D1_COLOR_F {
    D2D1_COLOR_F {
        a: c.a * clamp01(a),
        ..c
    }
}

/// The tweened value, snapped to the exact target once the animation is within float noise.
pub fn settle(tweened: f64, target: f64) -> f64 {
    if !target.is_finite() {
        return 0.0;
    }
    if !tweened.is_finite() || (tweened - target).abs() < 0.01 {
        target
    } else {
        tweened
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum HoverKey {
    Action(UiAction),
    Card(AccountKey),
    BarRow(AccountKey, usize),
    TotalTokensCard,
    TrendBar(usize),
    AccountTrend(AccountKey, usize),
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum ScalarKey {
    Toggle(UiAction),
    Collapse(AccountKey),
    Press(UiAction),
    HeaderGauge,
    ScrollbarVis,
    TokenSegX,
    TokenSegW,
    TotalTokensVal,
}

struct BarAnim {
    from: f32,
    to: f32,
    start: Instant,
}

/// Per-frame animation memory: tweened bar fills, hover fades, damped springs, kinetic scroll.
#[derive(Default)]
pub struct AnimState {
    bars: HashMap<AccountKey, Vec<(String, BarAnim)>>,
    hover: HashMap<HoverKey, f32>,
    scalars: HashMap<ScalarKey, f32>,
    visual_scroll: Option<f32>,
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
            .map_or(0.0, |l| now.saturating_duration_since(l).as_secs_f32().min(0.035));
        self.last = Some(now);
        self.now = Some(now);
        self.busy = false;
    }

    /// Snap visual scroll immediately (e.g. on view switch or window open).
    pub fn snap_scroll(&mut self, y: f32) {
        if y.is_finite() {
            self.visual_scroll = Some(y);
        }
    }

    /// Clear transient hover fades when switching views so unhovered controls don't ghost-flash.
    pub fn clear_hover(&mut self) {
        self.hover.clear();
    }

    /// Drop hover states tied to a viewport-culled account card so it cannot ghost-flash on scroll-in.
    pub fn clear_account_hover(&mut self, akey: AccountKey) {
        if self.hover.is_empty() {
            return;
        }
        self.hover.retain(|k, _| {
            !matches!(
                k,
                HoverKey::Card(a) | HoverKey::BarRow(a, _) | HoverKey::AccountTrend(a, _)
                    if *a == akey
            )
        });
    }

    /// Drop hover states for the Settings Providers section when culled off-screen.
    pub fn clear_provider_setting_hovers(&mut self) {
        if self.hover.is_empty() {
            return;
        }
        self.hover.retain(|k, _| {
            !matches!(
                k,
                HoverKey::Action(
                    UiAction::ShowAllProviders
                        | UiAction::ToggleProviderVisibility(_)
                        | UiAction::ToggleAccountVisibility(_)
                )
            )
        });
    }

    /// Smoothly follow target `scroll_y` with crisp exponential damping; settles cleanly.
    pub fn scroll(&mut self, target: f32, reduced_motion: bool) -> f32 {
        let target = if target.is_finite() { target } else { 0.0 };
        if reduced_motion {
            self.visual_scroll = Some(target);
            return target;
        }
        let cur = self.visual_scroll.filter(|v| v.is_finite()).unwrap_or(target);
        let (next, moving) = damp(cur, target, 22.0, self.dt, 0.25);
        self.visual_scroll = Some(next);
        if moving {
            self.busy = true;
        }
        next
    }

    /// Smoothly damp an arbitrary scalar toward `target` (e.g. toggle thumb, chevron angle, press detent).
    /// First observation initializes immediately to `target` so toggles never spuriously flip on first paint.
    pub fn scalar(&mut self, key: ScalarKey, target: f32, speed: f32, reduced_motion: bool) -> f32 {
        if !target.is_finite() {
            return self
                .scalars
                .get(&key)
                .copied()
                .filter(|v| v.is_finite())
                .unwrap_or(0.0);
        }
        let entry = self.scalars.entry(key).or_insert(target);
        if !entry.is_finite() || reduced_motion {
            *entry = target;
            return target;
        }
        let (next, moving) = damp(*entry, target, speed, self.dt, 0.004);
        *entry = next;
        if moving {
            self.busy = true;
        }
        next
    }

    pub fn hover(&mut self, key: HoverKey, on: bool, reduced_motion: bool) -> f32 {
        let target = if on { 1.0 } else { 0.0 };
        // Most controls are idle. Only retain keys while hovered or fading out.
        let v = if on {
            self.hover.entry(key).or_insert(0.0)
        } else if let Some(v) = self.hover.get_mut(&key) {
            v
        } else {
            return 0.0;
        };
        if !v.is_finite() {
            *v = 0.0;
        }
        let step = if reduced_motion {
            1.0
        } else {
            self.dt.max(0.0) / HOVER_ANIM_SECS
        };
        *v = if *v < target {
            (*v + step).min(target)
        } else {
            (*v - step).max(target)
        };
        let v = *v;
        if !on && v == 0.0 {
            self.hover.remove(&key);
        } else if v != target {
            self.busy = true;
        }
        v
    }

    pub fn clear_action_hover(&mut self, action: UiAction) {
        self.hover.remove(&HoverKey::Action(action));
    }

    pub fn clear_total_tokens_hover(&mut self) {
        self.hover.remove(&HoverKey::TotalTokensCard);
        for i in 0..7 {
            self.hover.remove(&HoverKey::TrendBar(i));
        }
    }

    /// Tweened bar fill in [0, 1]; starts from 0 the first time a bar is seen.
    pub fn bar(
        &mut self,
        account: AccountKey,
        label: &str,
        target: f32,
        reduced_motion: bool,
    ) -> f32 {
        let target = clamp01(target);
        let now = self.now.unwrap_or_else(Instant::now);
        let list = self.bars.entry(account).or_default();
        if reduced_motion {
            if let Some((_, existing)) = list.iter_mut().find(|(l, _)| l == label) {
                existing.from = target;
                existing.to = target;
                existing.start = now;
            } else {
                list.push((
                    label.to_owned(),
                    BarAnim {
                        from: target,
                        to: target,
                        start: now,
                    },
                ));
            }
            return target;
        }
        let e = if let Some((_, existing)) = list.iter_mut().find(|(l, _)| l == label) {
            existing
        } else {
            list.push((
                label.to_owned(),
                BarAnim {
                    from: 0.0,
                    to: target,
                    start: now,
                },
            ));
            &mut list.last_mut().unwrap().1
        };
        if (target - e.from).abs() <= 1e-4 && (target - e.to).abs() <= 1e-4 {
            e.from = target;
            e.to = target;
            return target;
        }
        let progress = |e: &BarAnim| now.saturating_duration_since(e.start).as_secs_f32() / BAR_ANIM_SECS;
        if (e.to - target).abs() > 1e-4 {
            let p = progress(e);
            e.from = if p >= 1.0 {
                e.to
            } else {
                e.from + (e.to - e.from) * ease_out_quint(p)
            };
            e.to = target;
            e.start = now;
        }
        let p = progress(e);
        let v = if p >= 1.0 {
            e.to = target;
            e.from = target;
            target
        } else {
            e.from + (e.to - e.from) * ease_out_quint(p)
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
        a.begin(t0 + std::time::Duration::from_millis(350));
        let mid = a.bar(key, "5h Session", 0.6, false);
        assert!(mid > 0.0 && mid < 0.6);
        a.begin(t0 + std::time::Duration::from_secs(1));
        assert_eq!(a.bar(key, "5h Session", 0.6, false), 0.6);
        assert!(!a.busy);
        assert_eq!(a.bar(key, "5h Session", 0.60005, false), 0.60005);
        assert_eq!(a.bar(key, "small", 0.00005, false), 0.00005);
        assert!(!a.busy);
        // Retarget starts from the current value, not from zero
        a.begin(t0 + std::time::Duration::from_millis(1100));
        assert_eq!(a.bar(key, "5h Session", 0.2, false), 0.60005);
    }

    #[test]
    fn idle_hover_keys_are_not_retained() {
        let mut anim = AnimState::default();
        let key = HoverKey::TrendBar(0);
        assert_eq!(anim.hover(key, false, false), 0.0);
        assert!(anim.hover.is_empty());
        assert_eq!(anim.hover(key, true, true), 1.0);
        assert_eq!(anim.hover(key, false, true), 0.0);
        assert!(anim.hover.is_empty());
        assert!(!anim.busy);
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

    #[test]
    fn scalar_scroll_and_flash_settle_cleanly() {
        let mut a = AnimState::default();
        let t0 = Instant::now();
        a.begin(t0);
        // First observation initializes at target without busy spin
        let k = ScalarKey::Toggle(UiAction::ToggleCompactMode);
        assert_eq!(a.scalar(k, 0.0, 20.0, false), 0.0);
        assert!(!a.busy);
        // Switching target drives motion then settles
        let mut cur = 0.0;
        for i in 1..=40 {
            a.begin(t0 + std::time::Duration::from_millis(16 * i));
            cur = a.scalar(k, 1.0, 20.0, false);
        }
        assert_eq!(cur, 1.0);
        assert!(!a.busy);

        // Kinetic scroll follows smoothly and settles
        a.snap_scroll(0.0);
        let mut sy = 0.0;
        for i in 41..=85 {
            a.begin(t0 + std::time::Duration::from_millis(16 * i));
            sy = a.scroll(120.0, false);
        }
        assert_eq!(sy, 120.0);
        assert!(!a.busy);

        // Flash envelope rises smoothly, peaks at 1.0, fades to 0.0
        let (a0, s0) = flash_envelope(0.0, 2.2, false);
        let (amid, smid) = flash_envelope(1.0, 2.2, false);
        let (aend, _) = flash_envelope(2.2, 2.2, false);
        assert_eq!(a0, 0.0);
        assert!(s0 > 0.0);
        assert_eq!((amid, smid), (1.0, 0.0));
        assert_eq!(aend, 0.0);
    }

    #[test]
    fn large_magnitude_scalar_settles_without_ulp_stall() {
        let mut a = AnimState::default();
        let t0 = Instant::now();
        a.begin(t0);
        let k = ScalarKey::TotalTokensVal;
        assert_eq!(a.scalar(k, 0.0, 14.0, false), 0.0);
        let mut cur = 0.0;
        for i in 1..=120 {
            a.begin(t0 + std::time::Duration::from_millis(16 * i));
            cur = a.scalar(k, 50_000_000.0, 14.0, false);
        }
        assert_eq!(cur, 50_000_000.0);
        assert!(!a.busy);
    }

    #[test]
    fn nan_inf_and_negative_dt_never_poison_or_stick_animations() {
        assert_eq!(ease_out_cubic(f32::NAN), 0.0);
        assert_eq!(ease_out_quint(f32::NAN), 0.0);
        assert_eq!(ease_out_cubic(f32::INFINITY), 1.0);
        assert_eq!(reveal(f32::NAN, 3, false), 1.0);
        assert_eq!(flash_envelope(f32::NAN, 2.2, false), (0.0, 0.0));
        assert_eq!(flash_envelope(-0.5, 2.2, false), (0.0, 0.0));
        assert_eq!(flash_envelope(0.5, 0.0, false), (0.0, 0.0));
        assert_eq!(settle(f64::NAN, 42.0), 42.0);
        assert_eq!(settle(10.0, f64::NAN), 0.0);

        let (v, moving) = damp(f32::NAN, 1.0, 10.0, 0.016, 0.004);
        assert_eq!((v, moving), (1.0, false));
        let (v, moving) = damp(0.0, f32::NAN, 10.0, 0.016, 0.004);
        assert_eq!((v, moving), (0.0, false));
        let (v, moving) = damp(0.0, 1.0, -5.0, 0.016, 0.004);
        assert_eq!((v, moving), (1.0, false));
        let (v, moving) = damp(0.2, 1.0, 10.0, -0.5, 0.004);
        assert_eq!((v, moving), (0.2, true));

        let mut a = AnimState::default();
        let t0 = Instant::now();
        a.begin(t0);
        let key = AccountKey::from_key("claude");
        assert_eq!(a.bar(key, "5h", f32::NAN, false), 0.0);
        assert_eq!(a.scalar(ScalarKey::HeaderGauge, f32::NAN, 10.0, false), 0.0);
        assert_eq!(a.scroll(f32::INFINITY, false), 0.0);
        assert!(!a.busy);
    }

    #[test]
    fn multiple_bars_per_account_track_independently_and_settle() {
        let mut a = AnimState::default();
        let t0 = Instant::now();
        a.begin(t0);
        let key = AccountKey::from_key("claude");
        assert_eq!(a.bar(key, "5h Session", 0.5, false), 0.0);
        assert_eq!(a.bar(key, "7d Weekly", 0.8, false), 0.0);
        assert!(a.busy);

        a.begin(t0 + std::time::Duration::from_millis(360));
        let v5 = a.bar(key, "5h Session", 0.5, false);
        let v7 = a.bar(key, "7d Weekly", 0.8, false);
        assert!(v5 > 0.0 && v5 < 0.5);
        assert!(v7 > v5 && v7 < 0.8);

        a.begin(t0 + std::time::Duration::from_secs(1));
        assert_eq!(a.bar(key, "5h Session", 0.5, false), 0.5);
        assert_eq!(a.bar(key, "7d Weekly", 0.8, false), 0.8);
        assert!(!a.busy);
    }
}
