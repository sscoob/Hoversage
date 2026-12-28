use super::*;

pub(super) fn token_sum(days: &[(chrono::NaiveDate, u64)]) -> u64 {
    days.iter()
        .fold(0u64, |total, day| total.saturating_add(day.1))
}

pub(super) fn contributors<'a>(
    report: &'a UsageReport,
    config: &AppConfig,
) -> Vec<(&'a ProviderSnapshot, u64)> {
    let mut rows: Vec<_> = report
        .providers
        .iter()
        .filter(|p| !config.is_snapshot_hidden(p))
        .map(|p| (p, token_sum(&p.daily_tokens)))
        .filter(|(_, count)| *count > 0)
        .collect();
    rows.sort_by_key(|(_, n)| std::cmp::Reverse(*n));
    rows.truncate(6);
    rows
}

pub(super) fn history_body_height(report: &UsageReport, config: &AppConfig) -> f32 {
    let n = report
        .providers
        .iter()
        .filter(|p| !config.is_snapshot_hidden(p) && p.daily_tokens.iter().any(|d| d.1 > 0))
        .take(6)
        .count()
        .max(1);
    CARD_GAP * 2.0 + HISTORY_CHART_H + 36.0 + 8.0 + n as f32 * CONTRIBUTOR_H
}

pub(crate) fn grouped_count(n: u64) -> String {
    let mut text = n.to_string();
    for pos in (1..text.len()).rev().skip(2).step_by(3) {
        text.insert(pos, ',');
    }
    text
}

pub(super) fn day_label(date: chrono::NaiveDate) -> String {
    use chrono::Datelike;
    const MONTHS: [&str; 12] = [
        "Jan", "Feb", "Mar", "Apr", "May", "Jun", "Jul", "Aug", "Sep", "Oct", "Nov", "Dec",
    ];
    let mon = MONTHS
        .get(date.month0() as usize)
        .copied()
        .unwrap_or("Jan");
    format!("{mon} {}", date.day())
}

pub(super) fn trend_label(&(date, count): &(chrono::NaiveDate, u64), today: bool) -> String {
    if today {
        format!("Today · {}", format_tokens_clean(count))
    } else {
        format!("{} · {}", day_label(date), format_tokens_clean(count))
    }
}

impl D2dRenderer {
    #[allow(clippy::too_many_arguments)]
    pub(super) unsafe fn draw_history(
        &self,
        rt: &ID2D1RenderTarget,
        b: &BrushSet,
        pal: &Palette,
        w: f32,
        bottom: f32,
        state: &UiState<'_>,
        hover: Option<(f32, f32)>,
        hit_zones: &mut Vec<HitZone>,
    ) -> (f32, bool) {
        let days = crate::history::recent(state.report, 30);
        let total = token_sum(&days);
        let avg = total / 30;
        let peak = days.iter().max_by_key(|day| day.1);
        let max = peak.map_or(0, |day| day.1);
        let start = HEADER_H - state.scroll_y;
        let shown = reveal(state.intro_t, 0, state.reduced_motion);
        let top = start + CARD_GAP;
        let left = PAD_X + 12.0;
        let right = w - left;
        let rect = |left, top, right, bottom| D2D_RECT_F {
            left,
            top,
            right,
            bottom,
        };
        let card = |y, height| {
            draw_card_shell(
                rt,
                b,
                pal,
                rect(PAD_X, y, w - PAD_X, y + height),
                0.0,
                None,
                0.0,
                None,
            );
        };
        card(top, HISTORY_CHART_H);
        let baseline = top + 142.0;
        let step = (right - left) / 30.0;
        let mut hovered_idx: Option<usize> = None;
        for i in 0..days.len() {
            let x = left + i as f32 * step;
            let slot = rect(x, top + 40.0, x + step, baseline);
            if hover.is_some_and(|(hx, hy)| {
                hx >= slot.left && hx < slot.right && hy >= slot.top && hy <= slot.bottom
            }) {
                hovered_idx = Some(i);
                break;
            }
        }
        if max == 0 {
            self.draw_text(
                rt,
                "No tokens recorded in the last 30 days",
                &self.fmt_center_muted,
                rect(left, top + 80.0, right, top + 110.0),
                &b.text_muted,
            );
        } else {
            let guide = b.set_scratch(with_alpha(pal.border, 0.55));
            for offset in [34.0, 68.0, 100.0] {
                let y = baseline - offset;
                rt.FillRectangle(&rect(left, y, right, y + 1.0), guide);
            }
            // Subtle baseline rail
            rt.FillRectangle(
                &rect(left, baseline, right, baseline + 1.0),
                b.set_scratch(with_alpha(pal.border, 0.85)),
            );
            // Subtle daily average benchmark across the 30-day plot
            if avg > 0 {
                let avg_h = (100.0 * avg as f32 / max as f32).clamp(4.0, 96.0);
                let avg_y = (baseline - avg_h).round() + 0.5;
                let avg_line = b.set_scratch(with_alpha(pal.accent, 0.42));
                if let Some(stroke) = &self.dash_stroke {
                    rt.DrawLine(
                        D2D_POINT_2F { x: left, y: avg_y },
                        D2D_POINT_2F { x: right, y: avg_y },
                        avg_line,
                        1.0,
                        stroke,
                    );
                } else {
                    let mut x = left;
                    while x < right {
                        let seg_r = (x + 5.0).min(right);
                        rt.FillRectangle(&rect(x, avg_y - 0.5, seg_r, avg_y + 0.5), avg_line);
                        x += 9.0;
                    }
                }
            }
        }
        let is_light = pal.bg.r > 0.5;
        let muted_top = if is_light {
            rgba_f(0.45, 0.46, 0.51, 0.42)
        } else {
            rgba_f(0.82, 0.84, 0.90, 0.34)
        };
        let muted_bot = if is_light {
            rgba_f(0.45, 0.46, 0.51, 0.18)
        } else {
            rgba_f(0.82, 0.84, 0.90, 0.18)
        };
        let mut hovered_bar_top: Option<(f32, f32)> = None;
        for (i, day) in days.iter().enumerate() {
            let x = left + i as f32 * step;
            let slot = rect(x, top + 40.0, x + step, baseline);
            let active = hovered_idx == Some(i);
            if active && max > 0 {
                rt.FillRoundedRectangle(
                    &D2D1_ROUNDED_RECT {
                        rect: slot,
                        radiusX: 3.0,
                        radiusY: 3.0,
                    },
                    b.set_scratch(with_alpha(pal.accent, if is_light { 0.08 } else { 0.10 })),
                );
            }
            let fade = self.anim.borrow_mut().hover(
                HoverKey::TrendBar(7 + i),
                active,
                state.reduced_motion,
            );
            let height = (100.0 * day.1 as f32 / max.max(1) as f32)
                .round()
                .max(if day.1 == 0 { 2.0 } else { 4.0 });
            let bar = rect(
                (x + 1.5).round(),
                baseline - height,
                (x + step - 1.5).round(),
                baseline,
            );
            let is_today = i + 1 == days.len();
            if active {
                hovered_bar_top = Some(((bar.left + bar.right) * 0.5, bar.top));
            }
            let bar_r = (height * 0.4).min(2.5);
            let rr = D2D1_ROUNDED_RECT {
                rect: bar,
                radiusX: bar_r,
                radiusY: bar_r,
            };
            // Flat-bottomed base cap so tall bars sit grounded flush on the baseline rail.
            let flat_base = (height > bar_r * 2.0).then(|| {
                rect(bar.left, (bar.bottom - bar_r).max(bar.top), bar.right, bar.bottom)
            });
            // Single-focus hover: when hovering a past bar, softly dim Today so only the hovered bar glows full accent.
            let accent_strength = if is_today {
                if hovered_idx.is_some() && !active {
                    0.38
                } else {
                    1.0
                }
            } else {
                fade
            };
            if accent_strength > 0.92 {
                b.hist_bar_accent.SetStartPoint(D2D_POINT_2F {
                    x: 0.0,
                    y: bar.top,
                });
                b.hist_bar_accent.SetEndPoint(D2D_POINT_2F {
                    x: 0.0,
                    y: bar.bottom,
                });
                b.hist_bar_accent.SetOpacity(1.0);
                rt.FillRoundedRectangle(&rr, &b.hist_bar_accent);
                if let Some(fb) = flat_base {
                    rt.FillRectangle(&fb, &b.hist_bar_accent);
                }
            } else if accent_strength > 0.01 {
                let col = mix(muted_top, pal.accent, accent_strength);
                let br = b.set_scratch(col);
                rt.FillRoundedRectangle(&rr, br);
                if let Some(fb) = flat_base {
                    rt.FillRectangle(&fb, br);
                }
            } else if day.1 == 0 {
                rt.FillRoundedRectangle(&rr, b.set_scratch(muted_bot));
            } else {
                b.hist_bar_muted.SetStartPoint(D2D_POINT_2F {
                    x: 0.0,
                    y: bar.top,
                });
                b.hist_bar_muted.SetEndPoint(D2D_POINT_2F {
                    x: 0.0,
                    y: bar.bottom,
                });
                rt.FillRoundedRectangle(&rr, &b.hist_bar_muted);
                if let Some(fb) = flat_base {
                    rt.FillRectangle(&fb, &b.hist_bar_muted);
                }
            }
        }
        // Anchored floating micro-tooltip positioned cleanly without colliding with bars or header
        if max > 0 {
            if let (Some(i), Some((cx, bar_top))) = (hovered_idx, hovered_bar_top) {
                if let Some(day) = days.get(i) {
                    let tip = trend_label(day, i + 1 == days.len());
                    let tw = (self.measure_text_width(&tip, &self.fmt_pill) + 14.0).clamp(58.0, 140.0);
                    let th = 20.0;
                    let mid_x = (left + right) * 0.5;
                    let (tx, ty, draw_stem) = if bar_top >= top + 66.0 {
                        let tx = (cx - tw * 0.5).clamp(left, (right - tw).max(left));
                        (tx, bar_top - th - 6.0, true)
                    } else if cx < mid_x {
                        ((cx + 7.0).min(right - tw), (bar_top + 2.0).max(top + 40.0), false)
                    } else {
                        ((cx - tw - 7.0).max(left), (bar_top + 2.0).max(top + 40.0), false)
                    };
                    if draw_stem && bar_top > ty + th + 1.0 {
                        rt.FillRectangle(
                            &rect(cx.round() - 0.5, ty + th, cx.round() + 0.5, bar_top - 1.0),
                            b.set_scratch(with_alpha(pal.accent, 0.55)),
                        );
                    }
                    let tr = rect(tx, ty, tx + tw, ty + th);
                    // Subtle elevation shadow beneath tooltip
                    rt.FillRoundedRectangle(
                        &D2D1_ROUNDED_RECT {
                            rect: rect(tr.left, tr.top + 1.5, tr.right, tr.bottom + 1.5),
                            radiusX: 6.0,
                            radiusY: 6.0,
                        },
                        b.set_scratch(rgba_f(0.0, 0.0, 0.0, if is_light { 0.14 } else { 0.32 })),
                    );
                    let trr = D2D1_ROUNDED_RECT {
                        rect: tr,
                        radiusX: 6.0,
                        radiusY: 6.0,
                    };
                    let tip_bg = if is_light {
                        rgba_f(0.11, 0.11, 0.13, 0.96)
                    } else {
                        rgba_f(0.15, 0.15, 0.17, 0.97)
                    };
                    let tip_border = if is_light {
                        rgba_f(0.0, 0.0, 0.0, 0.18)
                    } else {
                        rgba_f(1.0, 1.0, 1.0, 0.16)
                    };
                    let tip_fg = rgba_f(0.98, 0.98, 1.0, 1.0);
                    rt.FillRoundedRectangle(&trr, b.set_scratch(tip_bg));
                    rt.DrawRoundedRectangle(&trr, b.set_scratch(tip_border), 1.0, None);
                    self.draw_text_uncached(rt, &tip, &self.fmt_pill, tr, b.set_scratch(tip_fg));
                }
            }
        }
        self.draw_text(
            rt,
            "DAILY TOKENS",
            &self.fmt_section,
            rect(left, top + 8.0, left + 110.0, top + 31.0),
            &b.text_muted,
        );
        // Keep Today reference in top-right (dims calmly on hover so floating tooltip holds sole focus)
        if max > 0 {
            if let Some(today_day) = days.last() {
                let today_brush = if hovered_idx.is_some() {
                    &b.text_muted
                } else {
                    &b.accent_text
                };
                self.draw_text(
                    rt,
                    &trend_label(today_day, true),
                    &self.fmt_mono_right,
                    rect(left + 110.0, top + 8.0, right, top + 31.0),
                    today_brush,
                );
            }
        }
        if let Some(&(oldest, _)) = days.first() {
            self.draw_text(
                rt,
                &day_label(oldest),
                &self.fmt_small,
                rect(left, baseline + 3.0, left + 64.0, baseline + 21.0),
                &b.text_muted,
            );
        }
        // Crisp midpoint date ticks so the 30-day timeline reads effortlessly in both Dark & Light
        for idx in [9usize, 19usize] {
            if let Some(&(d, _)) = days.get(idx) {
                let mx = left + idx as f32 * step + step * 0.5;
                let lbl = day_label(d);
                let lw = self.measure_text_width(&lbl, &self.fmt_small).ceil() + 4.0;
                self.draw_text(
                    rt,
                    &lbl,
                    &self.fmt_small,
                    rect(mx - lw * 0.5, baseline + 3.0, mx + lw * 0.5, baseline + 21.0),
                    b.set_scratch(with_alpha(pal.text_muted, 0.90)),
                );
            }
        }
        let today_w = self.measure_text_width("Today", &self.fmt_small).ceil();
        self.draw_text(
            rt,
            "Today",
            &self.fmt_small,
            rect((right - today_w - 2.0).max(left + 84.0), baseline + 3.0, right, baseline + 21.0),
            &b.text_muted,
        );
        rt.FillRectangle(
            &rect(left, top + 168.0, right, top + 169.0),
            b.set_scratch(with_alpha(pal.border, 0.7)),
        );

        let (peak_title, peak_val): (Cow<'_, str>, Cow<'_, str>) = match peak.filter(|d| d.1 > 0) {
            Some(d) => {
                let title = if Some(d) == days.last() {
                    Cow::Borrowed("Peak · Today")
                } else {
                    Cow::Owned(format!("Peak · {}", day_label(d.0)))
                };
                (title, Cow::Owned(format_tokens_clean(d.1)))
            }
            None => (Cow::Borrowed("Peak Day"), Cow::Borrowed("—")),
        };
        // Subtle vertical stat separators for clear 3-column scan
        for div_x in [left + 114.0, left + 234.0] {
            rt.FillRectangle(
                &rect(div_x, top + 178.0, div_x + 1.0, top + 214.0),
                b.set_scratch(with_alpha(pal.border, 0.65)),
            );
        }
        for (x, end, label, value) in [
            (left, left + 108.0, Cow::Borrowed("30d Total"), Cow::Owned(format_tokens_clean(total))),
            (
                left + 124.0,
                left + 228.0,
                Cow::Borrowed("Daily Avg"),
                Cow::Owned(format_tokens_clean(avg)),
            ),
            (left + 244.0, right, peak_title, peak_val),
        ] {
            self.draw_text(
                rt,
                &label,
                &self.fmt_small,
                rect(x, top + 174.0, end, top + 191.0),
                &b.text_muted,
            );
            self.draw_text(
                rt,
                &value,
                &self.fmt_stat,
                rect(x, top + 192.0, end, top + 216.0),
                &b.text_pri,
            );
        }

        let y = top + HISTORY_CHART_H;
        self.draw_text(
            rt,
            "TOP ACCOUNTS · 30 DAYS",
            &self.fmt_section,
            rect(PAD_X + 2.0, y + 7.0, right, y + 35.0),
            &b.text_muted,
        );
        let y = y + 36.0;
        let rows = contributors(state.report, state.config);
        let height = rows.len().max(1) as f32 * CONTRIBUTOR_H + 8.0;
        card(y, height);
        if rows.is_empty() {
            self.draw_text(
                rt,
                "Accounts appear here after local activity syncs.",
                &self.fmt_center_muted,
                rect(left, y + 16.0, right, y + height),
                &b.text_muted,
            );
        }
        let top_count = rows.first().map_or(1, |(_, c)| (*c).max(1));
        let rank_tones = pal.share_bar_tones();
        for (i, (account, count)) in rows.iter().enumerate() {
            let ry = y + 4.0 + i as f32 * CONTRIBUTOR_H;
            let row_action = UiAction::CopyHistoryAccount(account.account_key());
            if ry + CONTRIBUTOR_H <= HEADER_H {
                self.anim.borrow_mut().clear_action_hover(row_action);
                continue;
            }
            if ry >= bottom {
                let mut anim = self.anim.borrow_mut();
                for (rem_acc, _) in &rows[i..] {
                    anim.clear_action_hover(UiAction::CopyHistoryAccount(rem_acc.account_key()));
                }
                break;
            }
            if i > 0 {
                rt.FillRectangle(
                    &rect(left, ry - 1.0, right, ry),
                    b.set_scratch(with_alpha(pal.border, 0.45)),
                );
            }
            let row_box = rect(PAD_X + 4.0, ry, w - PAD_X - 4.0, ry + CONTRIBUTOR_H - 2.0);
            let row_focused = state.focused_action == Some(row_action);
            let (row_hv, row_pv) = self.animate_press_hover(row_action, row_box, hover, state);
            let row_hovered = row_hv > 0.02 || row_focused;
            if row_hovered {
                let bg_alpha = if row_focused {
                    1.0
                } else {
                    row_hv
                };
                let bg = mix(
                    with_alpha(pal.btn_hover, bg_alpha),
                    with_alpha(pal.accent, 0.16),
                    row_pv * 0.65,
                );
                let rr = D2D1_ROUNDED_RECT {
                    rect: row_box,
                    radiusX: 7.0,
                    radiusY: 7.0,
                };
                rt.FillRoundedRectangle(&rr, b.set_scratch(bg));
            }
            hit_zones.push(HitZone {
                rect: row_box,
                action: row_action,
            });
            // Comparative bar scaling relative to the #1 account so rank differences read effortlessly.
            let rel_share = (*count as f64 / top_count as f64).min(1.0);
            let count_str = if row_hovered {
                grouped_count(*count)
            } else {
                format_tokens_clean(*count)
            };
            let value = format!(
                "{count_str} · {}",
                report_text::format_share(*count, total)
            );
            let split = right - self.measure_text_width(&value, &self.fmt_mono_right).ceil() - 4.0;
            // Monochrome provider glyph for instant visual recognition
            crate::ui::icons::draw_provider_icon(
                rt,
                account.id,
                left + 7.0,
                ry + 13.0,
                14.0,
                if row_hovered { &b.text_pri } else { &b.text_sec },
            );
            self.draw_text(
                rt,
                account.display_name(),
                &self.fmt_label,
                rect(left + 20.0, ry + 1.0, (split - 8.0).max(left + 50.0), ry + 25.0),
                &b.text_pri,
            );
            self.draw_text(
                rt,
                &value,
                &self.fmt_mono_right,
                rect(split, ry + 1.0, right, ry + 25.0),
                if row_hovered {
                    &b.text_pri
                } else {
                    &b.text_sec
                },
            );
            let track = rect(left, ry + 28.5, right, ry + 33.0);
            let track_r = 2.25;
            rt.FillRoundedRectangle(
                &D2D1_ROUNDED_RECT {
                    rect: track,
                    radiusX: track_r,
                    radiusY: track_r,
                },
                &b.track,
            );
            let width = ((right - left) * rel_share as f32).round().max(5.0);
            let bar_col = if row_hovered {
                pal.accent
            } else {
                rank_tones[i.min(3)]
            };
            rt.FillRoundedRectangle(
                &D2D1_ROUNDED_RECT {
                    rect: D2D_RECT_F {
                        right: (left + width).min(right),
                        ..track
                    },
                    radiusX: track_r,
                    radiusY: track_r,
                },
                b.set_scratch(bar_col),
            );
        }
        veil_section(rt, b, pal, w, top, y + height, shown);
        (y + height + CARD_GAP - start, shown < 1.0)
    }
}

const fn rgba_f(r: f32, g: f32, b: f32, a: f32) -> D2D1_COLOR_F {
    D2D1_COLOR_F { r, g, b, a }
}
