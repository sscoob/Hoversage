use super::*;

pub(super) fn token_sum(days: &[(String, u64)]) -> u64 {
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

pub(super) fn grouped_count(n: u64) -> String {
    let mut text = n.to_string();
    for pos in (1..text.len()).rev().skip(2).step_by(3) {
        text.insert(pos, ',');
    }
    text
}

pub(super) fn day_label(date: &str) -> String {
    chrono::NaiveDate::parse_from_str(date, "%Y-%m-%d")
        .map(|d| d.format("%b %-d").to_string())
        .unwrap_or_else(|_| date.to_owned())
}

pub(super) fn trend_label((date, count): &(String, u64), today: bool) -> String {
    let day = if today {
        "Today".to_owned()
    } else {
        day_label(date)
    };
    format!("{day} · {}", format_tokens(*count))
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
            );
        };
        card(top, HISTORY_CHART_H);
        let baseline = top + 142.0;
        let step = (right - left) / 30.0;
        if max == 0 {
            self.draw_text(
                rt,
                "No tokens recorded in the last 30 days",
                &self.fmt_center_muted,
                rect(left, top + 80.0, right, top + 110.0),
                &b.text_muted,
            );
        } else {
            let guide = b.set_scratch(with_alpha(pal.border, 0.72));
            for offset in [34.0, 68.0] {
                let y = baseline - offset;
                rt.FillRectangle(&rect(left, y, right, y + 1.0), guide);
            }
            // Subtle daily average benchmark across the 30-day plot
            if avg > 0 {
                let avg_h = (102.0 * avg as f32 / max as f32).clamp(4.0, 98.0);
                let avg_y = (baseline - avg_h).round() + 0.5;
                let avg_line = b.set_scratch(with_alpha(pal.accent, 0.44));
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
        let mut selected = days.last();
        for (i, day) in days.iter().enumerate() {
            let x = left + i as f32 * step;
            let slot = rect(x, top + 40.0, x + step, baseline);
            let active = hover.is_some_and(|(x, y)| {
                x >= slot.left && x < slot.right && y >= slot.top && y <= slot.bottom
            });
            if active {
                selected = Some(day);
                if max > 0 {
                    rt.FillRoundedRectangle(
                        &D2D1_ROUNDED_RECT {
                            rect: slot,
                            radiusX: 3.0,
                            radiusY: 3.0,
                        },
                        &b.accent_bg,
                    );
                }
            }
            let fade = self.anim.borrow_mut().hover(
                HoverKey::TrendBar(7 + i),
                active,
                state.reduced_motion,
            );
            let height = (102.0 * day.1 as f32 / max.max(1) as f32)
                .round()
                .max(if day.1 == 0 { 2.0 } else { 4.0 });
            let bar = rect(
                (x + 1.5).round(),
                baseline - height,
                (x + step - 1.5).round(),
                baseline,
            );
            let base = if i + 1 == days.len() {
                pal.accent
            } else {
                pal.text_muted
            };
            let bar_r = (height * 0.4).min(2.0);
            rt.FillRoundedRectangle(
                &D2D1_ROUNDED_RECT {
                    rect: bar,
                    radiusX: bar_r,
                    radiusY: bar_r,
                },
                b.set_scratch(mix(base, pal.accent, fade)),
            );
        }
        self.draw_text(
            rt,
            "DAILY TOKENS",
            &self.fmt_section,
            rect(left, top + 8.0, left + 110.0, top + 31.0),
            &b.text_muted,
        );
        if max > 0 {
            if let Some(day) = selected {
                self.draw_text(
                    rt,
                    &trend_label(day, Some(day) == days.last()),
                    &self.fmt_mono_right,
                    rect(left + 110.0, top + 8.0, right, top + 31.0),
                    &b.accent_text,
                );
            }
        }
        if let Some((oldest, _)) = days.first() {
            self.draw_text(
                rt,
                &day_label(oldest),
                &self.fmt_small,
                rect(left, baseline + 2.0, left + 80.0, baseline + 20.0),
                &b.text_muted,
            );
        }
        let today_w = self.measure_text_width("Today", &self.fmt_small).ceil();
        self.draw_text(
            rt,
            "Today",
            &self.fmt_small,
            rect((right - today_w - 2.0).max(left + 84.0), baseline + 2.0, right, baseline + 20.0),
            &b.text_muted,
        );
        rt.FillRectangle(&rect(left, top + 168.0, right, top + 169.0), &b.border);

        let peak_label = peak
            .filter(|d| d.1 > 0)
            .map(|d| trend_label(d, Some(d) == days.last()))
            .unwrap_or_else(|| "—".into());
        // Subtle vertical stat separators for clear 3-column scan
        for div_x in [left + 98.0, left + 198.0] {
            rt.FillRectangle(&rect(div_x, top + 178.0, div_x + 1.0, top + 212.0), &b.border);
        }
        for (idx, (x, end, label, value)) in [
            (left, left + 94.0, "30d Total", format_tokens(total)),
            (
                left + 106.0,
                left + 194.0,
                "Daily Avg",
                format_tokens(avg),
            ),
            (left + 206.0, right, "Peak Day", peak_label),
        ]
        .into_iter()
        .enumerate()
        {
            let label_x = if idx == 1 && avg > 0 {
                // Tiny dashed swatch linking the Daily Avg stat to the chart guideline
                let dash_b = b.set_scratch(with_alpha(pal.accent, 0.78));
                let dy = top + 183.5;
                rt.FillRectangle(&rect(x, dy, x + 4.0, dy + 1.2), dash_b);
                rt.FillRectangle(&rect(x + 6.0, dy, x + 10.0, dy + 1.2), dash_b);
                x + 14.0
            } else {
                x
            };
            self.draw_text(
                rt,
                label,
                &self.fmt_small,
                rect(label_x, top + 175.0, end, top + 192.0),
                &b.text_muted,
            );
            self.draw_text(
                rt,
                &value,
                &self.fmt_card_title,
                rect(x, top + 193.0, end, top + 215.0),
                &b.text_pri,
            );
        }

        let y = top + HISTORY_CHART_H;
        self.draw_text(
            rt,
            "TOP ACCOUNTS  ·  30 DAYS",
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
        for (i, (account, count)) in rows.into_iter().enumerate() {
            let ry = y + 4.0 + i as f32 * CONTRIBUTOR_H;
            if ry + CONTRIBUTOR_H <= HEADER_H {
                continue;
            }
            if ry >= bottom {
                break;
            }
            let row_box = rect(PAD_X + 4.0, ry, w - PAD_X - 4.0, ry + CONTRIBUTOR_H - 2.0);
            let row_action = UiAction::CopyHistoryAccount(account.account_key());
            let row_hovered =
                is_hovered(hover, row_box) || state.focused_action == Some(row_action);
            if row_hovered {
                rt.FillRoundedRectangle(
                    &D2D1_ROUNDED_RECT {
                        rect: row_box,
                        radiusX: 7.0,
                        radiusY: 7.0,
                    },
                    b.set_scratch(pal.btn_hover),
                );
            }
            hit_zones.push(HitZone {
                rect: row_box,
                action: row_action,
            });
            let share = (count as f64 / total.max(1) as f64).min(1.0);
            let count_str = if row_hovered {
                grouped_count(count)
            } else {
                format_tokens(count)
            };
            let value = format!(
                "{count_str}  ·  {}",
                report_text::format_share(count, total)
            );
            let split = right - self.measure_text_width(&value, &self.fmt_mono_right).ceil() - 4.0;
            self.draw_text(
                rt,
                account.display_name(),
                &self.fmt_label,
                rect(left, ry, (split - 8.0).max(left + 40.0), ry + 25.0),
                &b.text_pri,
            );
            self.draw_text(
                rt,
                &value,
                &self.fmt_mono_right,
                rect(split, ry, right, ry + 25.0),
                if row_hovered {
                    &b.text_pri
                } else {
                    &b.text_sec
                },
            );
            let track = rect(left, ry + 28.0, right, ry + 32.5);
            let track_r = 2.25;
            rt.FillRoundedRectangle(
                &D2D1_ROUNDED_RECT {
                    rect: track,
                    radiusX: track_r,
                    radiusY: track_r,
                },
                &b.track,
            );
            let width = ((right - left) * share as f32).round().max(4.5);
            rt.FillRoundedRectangle(
                &D2D1_ROUNDED_RECT {
                    rect: D2D_RECT_F {
                        right: (left + width).min(right),
                        ..track
                    },
                    radiusX: track_r,
                    radiusY: track_r,
                },
                &b.accent,
            );
        }
        veil_section(rt, b, pal, w, top, y + height, shown);
        (y + height + CARD_GAP - start, shown < 1.0)
    }
}
