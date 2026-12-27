use super::*;

const SETTINGS_ROW_H: f32 = 34.0;
const WINDOW_PREFS_COUNT: usize = 7;
const DISPLAY_PREFS_COUNT: usize = 10;
const ALERT_PREFS_COUNT: usize = 3;
const PROVIDERS: usize = ProviderId::all().len();

#[derive(Default)]
pub(super) struct ProviderCounts([usize; PROVIDERS]);

impl ProviderCounts {
    pub(super) fn new(report: &UsageReport) -> Self {
        let mut counts = [0; PROVIDERS];
        for p in &report.providers {
            counts[p.id as usize] += 1;
        }
        Self(counts)
    }

    fn rows(&self) -> usize {
        self.0.iter().map(|&n| n.max(1)).sum()
    }
}

pub(super) fn settings_body_height_dip(counts: &ProviderCounts) -> f32 {
    let rows = WINDOW_PREFS_COUNT + DISPLAY_PREFS_COUNT + ALERT_PREFS_COUNT + counts.rows();
    12.0 + 4.0 * 22.0 + 3.0 * 14.0 + rows as f32 * SETTINGS_ROW_H + 16.0
}

type PrefRow<'a> = (&'a str, PrefControl, UiAction);

/// Reserve one slot per provider or account. Fill the slots in report order so
/// interleaved accounts stay together without allocating a Vec per provider.
pub(super) fn provider_setting_rows<'a>(
    report: &'a UsageReport,
    config: &'a AppConfig,
    counts: &ProviderCounts,
) -> Vec<PrefRow<'a>> {
    let mut next = [0; PROVIDERS];
    let mut rows = Vec::with_capacity(counts.rows());
    for &id in ProviderId::all() {
        let i = id as usize;
        next[i] = rows.len();
        let shown = !config.hidden_providers.contains(&id);
        let label = config
            .account_nicknames
            .get(id.as_str())
            .map_or(id.display_name(), String::as_str);
        rows.resize_with(rows.len() + counts.0[i].max(1), || {
            (
                label,
                PrefControl::ProviderToggle {
                    id,
                    shown,
                    live: false,
                },
                UiAction::ToggleProviderVisibility(id),
            )
        });
    }
    for p in &report.providers {
        let i = p.id as usize;
        let row = &mut rows[next[i]];
        next[i] += 1;
        let hidden = p.in_keys(&config.hidden_accounts);
        if counts.0[i] > 1 || hidden {
            row.0 = p.display_name();
            row.2 = UiAction::ToggleAccountVisibility(p.account_key());
        } else if let Some(name) = &p.nickname {
            row.0 = name;
        }
        if let PrefControl::ProviderToggle { shown, live, .. } = &mut row.1 {
            *shown &= !hidden;
            *live = matches!(
                p.status,
                ProviderStatus::Connected | ProviderStatus::RateLimited
            );
        }
    }
    rows
}

pub(super) enum PrefControl {
    Toggle(bool),
    ProviderToggle {
        id: ProviderId,
        shown: bool,
        live: bool,
    },
    Pill {
        text: std::borrow::Cow<'static, str>,
        swatch: bool,
    },
}

impl D2dRenderer {
    #[allow(clippy::too_many_arguments)]
    pub(super) unsafe fn draw_settings(
        &self,
        rt: &ID2D1RenderTarget,
        b: &BrushSet,
        pal: &Palette,
        w: f32,
        bottom: f32,
        counts: &ProviderCounts,
        state: &UiState<'_>,
        body_hover: Option<(f32, f32)>,
        hit_zones: &mut Vec<HitZone>,
    ) -> (f32, bool) {
        let start_y = HEADER_H - state.scroll_y;
        let mut y = start_y + 12.0;

        let window_prefs: [PrefRow<'_>; WINDOW_PREFS_COUNT] = [
            (
                "Always on Top",
                PrefControl::Toggle(state.config.always_on_top),
                UiAction::SettingsAlwaysOnTop,
            ),
            (
                "Auto-hide on Click Away",
                PrefControl::Toggle(state.config.auto_hide_on_blur),
                UiAction::ToggleAutoHide,
            ),
            (
                "Compact Mode",
                PrefControl::Toggle(state.config.compact_mode),
                UiAction::ToggleCompactMode,
            ),
            (
                "Window Opacity",
                PrefControl::Pill {
                    text: state.config.opacity_label().into(),
                    swatch: false,
                },
                UiAction::CycleOpacity,
            ),
            (
                "Global Hotkey",
                PrefControl::Pill {
                    text: state.config.effective_hotkey_preset().label().into(),
                    swatch: false,
                },
                UiAction::ToggleGlobalHotkey,
            ),
            (
                "Start with Windows",
                PrefControl::Toggle(state.autostart_enabled),
                UiAction::ToggleAutostart,
            ),
            (
                "Windows Search Shortcut",
                PrefControl::Toggle(state.shortcut_enabled),
                UiAction::ToggleShortcut,
            ),
        ];

        let display_prefs: [PrefRow<'_>; DISPLAY_PREFS_COUNT] = [
            (
                "Appearance",
                PrefControl::Pill {
                    text: state.config.theme_label().into(),
                    swatch: false,
                },
                UiAction::CycleTheme,
            ),
            (
                "Accent Color",
                PrefControl::Pill {
                    text: state.config.accent.label().into(),
                    swatch: true,
                },
                UiAction::CycleAccent,
            ),
            (
                "Bar Display",
                PrefControl::Pill {
                    text: match state.config.percent_display {
                        PercentDisplay::Used => "% Used".into(),
                        PercentDisplay::Remaining => "% Remaining".into(),
                    },
                    swatch: false,
                },
                UiAction::TogglePercentDisplay,
            ),
            (
                "Provider Icons",
                PrefControl::Toggle(state.config.show_provider_icons),
                UiAction::ToggleProviderIcons,
            ),
            (
                "Total Tokens Summary",
                PrefControl::Toggle(state.config.show_total_tokens),
                UiAction::ToggleShowTotalTokens,
            ),
            (
                "Token Window",
                PrefControl::Pill {
                    text: state.config.token_period.label().into(),
                    swatch: false,
                },
                UiAction::CycleTokenPeriod,
            ),
            (
                "Card Order",
                PrefControl::Pill {
                    text: state.config.sort_order.label().into(),
                    swatch: false,
                },
                UiAction::CycleSortOrder,
            ),
            (
                "Auto-Refresh",
                PrefControl::Pill {
                    text: format!("Every {}", state.config.refresh_label()).into(),
                    swatch: false,
                },
                UiAction::CycleRefreshInterval,
            ),
            (
                "Show Offline Providers",
                PrefControl::Toggle(state.config.show_disconnected),
                UiAction::ToggleShowDisconnected,
            ),
            (
                "Ambient Motion",
                PrefControl::Toggle(state.config.ambient_motion),
                UiAction::ToggleAmbientMotion,
            ),
        ];

        let alert_prefs: [PrefRow<'_>; ALERT_PREFS_COUNT] = [
            (
                "Limit Alerts",
                PrefControl::Toggle(state.config.limit_alerts),
                UiAction::ToggleLimitAlerts,
            ),
            (
                "Alert Sound",
                PrefControl::Toggle(state.config.alert_sound),
                UiAction::ToggleAlertSound,
            ),
            (
                "Alert Levels",
                PrefControl::Pill {
                    text: state.config.alert_preset.label().into(),
                    swatch: false,
                },
                UiAction::CycleAlertPreset,
            ),
        ];

        let mut busy = false;
        let sections: [(&str, &[PrefRow<'_>]); 3] = [
            ("WINDOW & APP", &window_prefs),
            ("DISPLAY & SYNC", &display_prefs),
            ("ALERTS", &alert_prefs),
        ];
        for (index, (title, prefs)) in sections.into_iter().enumerate() {
            y = self.draw_pref_section(
                rt, b, pal, w, bottom, y, index, title, None, prefs, state, body_hover, hit_zones,
                &mut busy,
            ) + 14.0;
        }

        if y >= bottom {
            self.anim.borrow_mut().clear_provider_setting_hovers();
            return (settings_body_height_dip(counts), busy);
        }
        let provider_prefs = provider_setting_rows(state.report, state.config, counts);
        let live_count = provider_prefs
            .iter()
            .filter(|(_, c, _)| {
                matches!(
                    c,
                    PrefControl::ProviderToggle {
                        shown: true,
                        live: true,
                        ..
                    }
                )
            })
            .count();
        let shown_count = provider_prefs
            .iter()
            .filter(|(_, c, _)| matches!(c, PrefControl::ProviderToggle { shown: true, .. }))
            .count();
        let total_rows = provider_prefs.len();
        let has_hidden = !state.config.hidden_providers.is_empty()
            || !state.config.hidden_accounts.is_empty();
        let providers_title = if shown_count < total_rows {
            format!("PROVIDERS · {shown_count}/{total_rows} SHOWN")
        } else if live_count > 0 {
            format!("PROVIDERS · {live_count} LIVE")
        } else {
            "PROVIDERS · VISIBLE ON DASHBOARD".to_string()
        };
        let header_action = has_hidden.then_some(("Show all", UiAction::ShowAllProviders));
        y = self.draw_pref_section(
            rt,
            b,
            pal,
            w,
            bottom,
            y,
            3,
            &providers_title,
            header_action,
            &provider_prefs,
            state,
            body_hover,
            hit_zones,
            &mut busy,
        ) + 16.0;
        (y - start_y, busy)
    }

    #[allow(clippy::too_many_arguments)]
    unsafe fn draw_pref_section(
        &self,
        rt: &ID2D1RenderTarget,
        b: &BrushSet,
        pal: &Palette,
        w: f32,
        bottom: f32,
        y: f32,
        section_idx: usize,
        title: &str,
        header_action: Option<(&str, UiAction)>,
        prefs: &[PrefRow<'_>],
        state: &UiState<'_>,
        body_hover: Option<(f32, f32)>,
        hit_zones: &mut Vec<HitZone>,
        busy: &mut bool,
    ) -> f32 {
        let shown = reveal(state.intro_t, section_idx, state.reduced_motion);
        let box_h = prefs.len() as f32 * SETTINGS_ROW_H;
        let end = y + 22.0 + box_h;
        if y >= bottom || end + 12.0 <= HEADER_H {
            let mut anim = self.anim.borrow_mut();
            if let Some((_, btn_action)) = header_action {
                anim.clear_action_hover(btn_action);
            }
            for (_, _, action) in prefs {
                anim.clear_action_hover(*action);
            }
            return end;
        }
        if shown < 1.0 {
            *busy = true;
        }
        let off = (1.0 - shown) * 12.0;
        let sec_y = y + off;

        let mut title_right = w - PAD_X;
        if let Some((btn_label, btn_action)) = header_action {
            let bw = (self.measure_text_width(btn_label, &self.fmt_pill) + 12.0).clamp(52.0, 96.0);
            let btn_rect = D2D_RECT_F {
                left: w - PAD_X - bw,
                top: sec_y - 2.0,
                right: w - PAD_X,
                bottom: sec_y + 18.0,
            };
            if btn_rect.bottom > HEADER_H && btn_rect.top < bottom {
                let (hv, pv) = self.animate_press_hover(btn_action, btn_rect, body_hover, state);
                let fill = b.set_scratch(mix(pal.accent_bg, pal.btn_hover, hv * 0.5 + pv * 0.2));
                rt.FillRoundedRectangle(
                    &D2D1_ROUNDED_RECT {
                        rect: btn_rect,
                        radiusX: 5.0,
                        radiusY: 5.0,
                    },
                    fill,
                );
                self.draw_text(rt, btn_label, &self.fmt_pill, btn_rect, &b.accent_text);
                hit_zones.push(HitZone {
                    rect: btn_rect,
                    action: btn_action,
                });
            } else {
                self.anim.borrow_mut().clear_action_hover(btn_action);
            }
            title_right = btn_rect.left - 8.0;
        }

        self.draw_text(
            rt,
            title,
            &self.fmt_section,
            D2D_RECT_F {
                left: PAD_X + 2.0,
                top: sec_y,
                right: title_right,
                bottom: sec_y + 16.0,
            },
            &b.text_sec,
        );
        let box_y = sec_y + 22.0;
        let box_rect = D2D_RECT_F {
            left: PAD_X,
            top: box_y,
            right: w - PAD_X,
            bottom: box_y + box_h,
        };
        draw_card_shell(rt, b, pal, box_rect, 0.0, None, 0.0, None);

        for (i, (label, control, action)) in prefs.iter().enumerate() {
            let ry = box_y + i as f32 * SETTINGS_ROW_H;
            if ry + SETTINGS_ROW_H <= HEADER_H {
                self.anim.borrow_mut().clear_action_hover(*action);
                continue;
            }
            if ry >= bottom {
                let mut anim = self.anim.borrow_mut();
                for (_, _, rest_action) in &prefs[i..] {
                    anim.clear_action_hover(*rest_action);
                }
                break;
            }
            if i > 0 {
                let div_b = b.set_scratch(with_alpha(pal.border, 0.65));
                rt.FillRectangle(
                    &D2D_RECT_F {
                        left: PAD_X + 14.0,
                        top: ry,
                        right: w - PAD_X - 14.0,
                        bottom: ry + 1.0,
                    },
                    div_b,
                );
            }
            let dimmed = !state.config.limit_alerts
                && matches!(action, UiAction::ToggleAlertSound | UiAction::CycleAlertPreset);
            let row_rect = D2D_RECT_F {
                left: PAD_X + 1.0,
                top: ry + 1.0,
                right: w - PAD_X - 1.0,
                bottom: ry + SETTINGS_ROW_H - 1.0,
            };
            let (hv, pv) = self.animate_press_hover(*action, row_rect, body_hover, state);
            if hv > 0.0 {
                let hbg = b.set_scratch(with_alpha(pal.btn_hover, hv * (1.0 - 0.2 * pv)));
                rt.FillRoundedRectangle(
                    &D2D1_ROUNDED_RECT {
                        rect: row_rect,
                        radiusX: 8.0,
                        radiusY: 8.0,
                    },
                    hbg,
                );
            }
            match control {
                PrefControl::Toggle(is_on) => {
                    self.draw_text(
                        rt,
                        label,
                        &self.fmt_label,
                        D2D_RECT_F {
                            left: PAD_X + 13.0,
                            top: ry,
                            right: w - PAD_X - 52.0,
                            bottom: ry + SETTINGS_ROW_H,
                        },
                        if dimmed { &b.text_muted } else { &b.text_pri },
                    );
                    let on_t = self.anim.borrow_mut().scalar(
                        ScalarKey::Toggle(*action),
                        if *is_on { 1.0 } else { 0.0 },
                        22.0,
                        state.reduced_motion,
                    );
                    draw_animated_toggle(
                        rt,
                        b,
                        pal,
                        w - PAD_X - 12.0,
                        ry + SETTINGS_ROW_H * 0.5,
                        on_t,
                        dimmed,
                    );
                }
                PrefControl::ProviderToggle { id, shown, live } => {
                    let on_t = self.anim.borrow_mut().scalar(
                        ScalarKey::Toggle(*action),
                        if *shown { 1.0 } else { 0.0 },
                        22.0,
                        state.reduced_motion,
                    );
                    let icx = PAD_X + 20.0;
                    let icy = ry + SETTINGS_ROW_H * 0.5;
                    let icon_b = if *shown {
                        &b.text_sec
                    } else {
                        b.set_scratch(with_alpha(pal.text_muted, 0.55))
                    };
                    crate::ui::icons::draw_provider_icon(rt, *id, icx, icy, 14.5, icon_b);
                    if *shown && *live {
                        // Crisp presence pip with card knockout ring
                        rt.FillEllipse(
                            &D2D1_ELLIPSE {
                                point: D2D_POINT_2F {
                                    x: icx + 5.8,
                                    y: icy + 5.0,
                                },
                                radiusX: 3.1,
                                radiusY: 3.1,
                            },
                            &b.card,
                        );
                        rt.FillEllipse(
                            &D2D1_ELLIPSE {
                                point: D2D_POINT_2F {
                                    x: icx + 5.8,
                                    y: icy + 5.0,
                                },
                                radiusX: 2.1,
                                radiusY: 2.1,
                            },
                            &b.accent,
                        );
                    }
                    self.draw_text(
                        rt,
                        label,
                        &self.fmt_label,
                        D2D_RECT_F {
                            left: PAD_X + 35.0,
                            top: ry,
                            right: w - PAD_X - 52.0,
                            bottom: ry + SETTINGS_ROW_H,
                        },
                        if *shown { &b.text_pri } else { &b.text_muted },
                    );
                    draw_animated_toggle(
                        rt,
                        b,
                        pal,
                        w - PAD_X - 12.0,
                        icy,
                        on_t,
                        false,
                    );
                }
                PrefControl::Pill { text, swatch } => {
                    let swatch_pad = if *swatch { 12.0 } else { 0.0 };
                    let chev_pad = 12.0;
                    let pw = (self.measure_text_width(text, &self.fmt_pill)
                        + 18.0
                        + swatch_pad
                        + chev_pad)
                        .clamp(56.0, 134.0);
                    self.draw_text(
                        rt,
                        label,
                        &self.fmt_label,
                        D2D_RECT_F {
                            left: PAD_X + 13.0,
                            top: ry,
                            right: w - PAD_X - 20.0 - pw,
                            bottom: ry + SETTINGS_ROW_H,
                        },
                        if dimmed { &b.text_muted } else { &b.text_pri },
                    );
                    let pr = D2D_RECT_F {
                        left: w - PAD_X - 12.0 - pw,
                        top: ry + 6.0,
                        right: w - PAD_X - 12.0,
                        bottom: ry + SETTINGS_ROW_H - 6.0,
                    };
                    let pill_rr = D2D1_ROUNDED_RECT {
                        rect: pr,
                        radiusX: 6.5,
                        radiusY: 6.5,
                    };
                    let use_accent = !dimmed && *swatch;
                    rt.FillRoundedRectangle(
                        &pill_rr,
                        if use_accent { &b.accent_bg } else { &b.pill_bg },
                    );
                    let border_col = if use_accent {
                        with_alpha(pal.accent, 0.32)
                    } else {
                        with_alpha(pal.border, if dimmed { 0.45 } else { 0.78 })
                    };
                    rt.DrawRoundedRectangle(&pill_rr, b.set_scratch(border_col), 1.0, None);
                    if *swatch {
                        rt.FillEllipse(
                            &D2D1_ELLIPSE {
                                point: D2D_POINT_2F {
                                    x: pr.left + 10.5,
                                    y: ry + SETTINGS_ROW_H * 0.5,
                                },
                                radiusX: 3.3,
                                radiusY: 3.3,
                            },
                            &b.accent,
                        );
                    }
                    let txt_brush = if use_accent {
                        &b.accent_text
                    } else if dimmed {
                        &b.text_muted
                    } else {
                        &b.text_pri
                    };
                    self.draw_text(
                        rt,
                        text,
                        &self.fmt_pill,
                        D2D_RECT_F {
                            left: pr.left + 3.0 + swatch_pad,
                            right: pr.right - chev_pad - 2.0,
                            ..pr
                        },
                        txt_brush,
                    );
                    let chev_b = b.set_scratch(with_alpha(
                        if use_accent {
                            pal.accent_text
                        } else {
                            pal.text_muted
                        },
                        if dimmed { 0.5 } else { 0.85 },
                    ));
                    crate::ui::icons::draw_down_chevron_sm(
                        rt,
                        pr.right - 9.0,
                        ry + SETTINGS_ROW_H * 0.5 - 0.5,
                        chev_b,
                    );
                }
            }
            hit_zones.push(HitZone {
                rect: row_rect,
                action: *action,
            });
        }

        veil_section(rt, b, pal, w, sec_y, box_y + box_h, shown);
        end
    }
}

unsafe fn draw_animated_toggle(
    rt: &ID2D1RenderTarget,
    b: &BrushSet,
    pal: &Palette,
    right: f32,
    cy: f32,
    on_t: f32,
    dimmed: bool,
) {
    let t = on_t.clamp(0.0, 1.0);
    let is_light = pal.bg.r > 0.5;
    let on_track = if is_light {
        pal.accent
    } else {
        mix(pal.accent, pal.bg, 0.14)
    };
    let mut track_col = mix(pal.pill_bg, on_track, t);
    let mut border_col = mix(pal.border, on_track, t);
    // Always use a crisp luminous white thumb when ON in both Dark & Light modes
    // (avoids dark-hole inverted thumbs; Mono accent in Dark uses subtle dark ink thumb).
    let accent_luma = 0.2126 * on_track.r + 0.7152 * on_track.g + 0.0722 * on_track.b;
    let on_thumb = if !is_light && accent_luma > 0.68 {
        pal.bg
    } else {
        D2D1_COLOR_F {
            r: 0.99,
            g: 0.99,
            b: 1.0,
            a: 1.0,
        }
    };
    let off_thumb = if is_light {
        D2D1_COLOR_F {
            r: 0.56,
            g: 0.56,
            b: 0.60,
            a: 1.0,
        }
    } else {
        D2D1_COLOR_F {
            r: 0.62,
            g: 0.62,
            b: 0.66,
            a: 1.0,
        }
    };
    let mut thumb_col = mix(off_thumb, on_thumb, t);
    if dimmed {
        track_col.a *= 0.45;
        border_col.a *= 0.45;
        thumb_col.a *= 0.50;
    }
    let w = 31.0f32;
    let h = 17.0f32;
    let left = right - w;
    let top = cy - h * 0.5;
    let rr = D2D1_ROUNDED_RECT {
        rect: D2D_RECT_F {
            left,
            top,
            right,
            bottom: top + h,
        },
        radiusX: h * 0.5,
        radiusY: h * 0.5,
    };
    let tb = b.set_scratch(track_col);
    rt.FillRoundedRectangle(&rr, tb);
    let bb = b.set_scratch(border_col);
    rt.DrawRoundedRectangle(&rr, bb, 1.0, None);
    let thumb_cx = left + h * 0.5 + (w - h) * t;
    // Soft micro-shadow beneath thumb for tactile hardware feel
    let shadow_b = b.set_scratch(D2D1_COLOR_F {
        r: 0.0,
        g: 0.0,
        b: 0.0,
        a: if is_light { 0.14 } else { 0.28 },
    });
    rt.FillEllipse(
        &D2D1_ELLIPSE {
            point: D2D_POINT_2F {
                x: thumb_cx,
                y: cy + 0.7,
            },
            radiusX: 5.8,
            radiusY: 5.8,
        },
        shadow_b,
    );
    let kb = b.set_scratch(thumb_col);
    rt.FillEllipse(
        &D2D1_ELLIPSE {
            point: D2D_POINT_2F { x: thumb_cx, y: cy },
            radiusX: 5.7,
            radiusY: 5.7,
        },
        kb,
    );
}
