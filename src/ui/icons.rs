//! Crisp vector icons rendered via Direct2D with cached device-independent path geometries.
use crate::types::ProviderId;
use std::cell::RefCell;
use windows::Foundation::Numerics::Matrix3x2;
use windows::Win32::Graphics::Direct2D::Common::{
    D2D1_FIGURE_BEGIN_FILLED, D2D1_FIGURE_BEGIN_HOLLOW, D2D1_FIGURE_END_CLOSED,
    D2D1_FIGURE_END_OPEN, D2D_POINT_2F, D2D_RECT_F, D2D_SIZE_F,
};
use windows::Win32::Graphics::Direct2D::{
    ID2D1RenderTarget, ID2D1Factory, ID2D1PathGeometry, ID2D1SolidColorBrush, D2D1_ARC_SEGMENT,
    D2D1_ARC_SIZE_LARGE, D2D1_ARC_SIZE_SMALL, D2D1_ELLIPSE, D2D1_ROUNDED_RECT,
    D2D1_SWEEP_DIRECTION_CLOCKWISE,
};

fn sanitize_range(v: f32, min: f32, max: f32, fallback: f32) -> f32 {
    if v.is_finite() {
        v.clamp(min, max)
    } else {
        fallback
    }
}

/// Device-independent vector geometries built once at startup (eliminates per-frame COM churn).
pub struct IconGeometries {
    refresh_ring: ID2D1PathGeometry,
    refresh_head: ID2D1PathGeometry,
    gauge_arc: RefCell<Option<(u16, ID2D1PathGeometry)>>,
}

impl IconGeometries {
    pub fn new(factory: &ID2D1Factory) -> windows::core::Result<Self> {
        unsafe {
            let r = 5.5f32;
            let start = (-30.0f32).to_radians();
            let refresh_ring = factory.CreatePathGeometry()?;
            let sink = refresh_ring.Open()?;
            sink.BeginFigure(
                D2D_POINT_2F {
                    x: r * start.cos(),
                    y: r * start.sin(),
                },
                D2D1_FIGURE_BEGIN_HOLLOW,
            );
            sink.AddArc(&D2D1_ARC_SEGMENT {
                point: D2D_POINT_2F { x: 0.0, y: -r },
                size: D2D_SIZE_F {
                    width: r,
                    height: r,
                },
                rotationAngle: 0.0,
                sweepDirection: D2D1_SWEEP_DIRECTION_CLOCKWISE,
                arcSize: D2D1_ARC_SIZE_LARGE,
            });
            sink.EndFigure(D2D1_FIGURE_END_OPEN);
            sink.Close()?;

            let refresh_head = factory.CreatePathGeometry()?;
            let sink = refresh_head.Open()?;
            sink.BeginFigure(D2D_POINT_2F { x: 3.0, y: -r }, D2D1_FIGURE_BEGIN_FILLED);
            sink.AddLine(D2D_POINT_2F {
                x: -0.6,
                y: -r - 3.0,
            });
            sink.AddLine(D2D_POINT_2F {
                x: -0.6,
                y: -r + 3.0,
            });
            sink.EndFigure(D2D1_FIGURE_END_CLOSED);
            sink.Close()?;

            Ok(Self {
                refresh_ring,
                refresh_head,
                gauge_arc: RefCell::new(None),
            })
        }
    }

    pub unsafe fn draw_refresh(
        &self,
        rt: &ID2D1RenderTarget,
        cx: f32,
        cy: f32,
        angle_deg: f32,
        brush: &ID2D1SolidColorBrush,
    ) {
        if !cx.is_finite() || !cy.is_finite() {
            return;
        }
        let mut transform = Matrix3x2::translation(cx, cy);
        if angle_deg.is_finite() && angle_deg != 0.0 {
            transform = Matrix3x2::rotation(angle_deg, 0.0, 0.0) * transform;
        }
        rt.SetTransform(&transform);
        rt.DrawGeometry(&self.refresh_ring, brush, 1.5, None);
        rt.FillGeometry(&self.refresh_head, brush, None);
        rt.SetTransform(&Matrix3x2::identity());
    }

    /// Live precision brand gauge mark with cached origin-centered arc geometry (eliminates
    /// per-frame `CreatePathGeometry` COM allocations while spinning or hovering).
    #[allow(clippy::too_many_arguments)]
    pub unsafe fn draw_gauge_logo(
        &self,
        factory: &ID2D1Factory,
        rt: &ID2D1RenderTarget,
        cx: f32,
        cy: f32,
        fill_frac: f32,
        spin_deg: f32,
        track_brush: &ID2D1SolidColorBrush,
        arc_brush: &ID2D1SolidColorBrush,
        dot_brush: &ID2D1SolidColorBrush,
    ) {
        if !cx.is_finite() || !cy.is_finite() {
            return;
        }
        let r = 7.5f32;
        rt.DrawEllipse(
            &D2D1_ELLIPSE {
                point: D2D_POINT_2F { x: cx, y: cy },
                radiusX: r,
                radiusY: r,
            },
            track_brush,
            2.1,
            None,
        );

        let frac = sanitize_range(fill_frac, 0.08, 1.0, 0.72);
        let spin_deg = if spin_deg.is_finite() { spin_deg } else { 0.0 };
        if frac >= 0.995 {
            rt.DrawEllipse(
                &D2D1_ELLIPSE {
                    point: D2D_POINT_2F { x: cx, y: cy },
                    radiusX: r,
                    radiusY: r,
                },
                arc_brush,
                2.1,
                None,
            );
        } else {
            let bucket = (frac * 1000.0).round() as u16;
            let mut cached = self.gauge_arc.borrow_mut();
            let needs_rebuild = !matches!(cached.as_ref(), Some((b, _)) if *b == bucket);
            if needs_rebuild {
                if let Ok(path) = factory.CreatePathGeometry() {
                    if let Ok(sink) = path.Open() {
                        let start_angle = -std::f32::consts::FRAC_PI_2;
                        let sweep = (bucket as f32 / 1000.0) * std::f32::consts::TAU;
                        let end_angle = start_angle + sweep;
                        let p0 = D2D_POINT_2F {
                            x: r * start_angle.cos(),
                            y: r * start_angle.sin(),
                        };
                        let p1 = D2D_POINT_2F {
                            x: r * end_angle.cos(),
                            y: r * end_angle.sin(),
                        };
                        sink.BeginFigure(p0, D2D1_FIGURE_BEGIN_HOLLOW);
                        sink.AddArc(&D2D1_ARC_SEGMENT {
                            point: p1,
                            size: D2D_SIZE_F {
                                width: r,
                                height: r,
                            },
                            rotationAngle: 0.0,
                            sweepDirection: D2D1_SWEEP_DIRECTION_CLOCKWISE,
                            arcSize: if sweep > std::f32::consts::PI {
                                D2D1_ARC_SIZE_LARGE
                            } else {
                                D2D1_ARC_SIZE_SMALL
                            },
                        });
                        sink.EndFigure(D2D1_FIGURE_END_OPEN);
                        if sink.Close().is_ok() {
                            *cached = Some((bucket, path));
                        }
                    }
                }
            }
            if let Some((_, ref path)) = *cached {
                let mut transform = Matrix3x2::translation(cx, cy);
                if spin_deg != 0.0 {
                    transform = Matrix3x2::rotation(spin_deg, 0.0, 0.0) * transform;
                }
                rt.SetTransform(&transform);
                rt.DrawGeometry(path, arc_brush, 2.1, None);
                rt.SetTransform(&Matrix3x2::identity());
            }
        }

        rt.FillEllipse(
            &D2D1_ELLIPSE {
                point: D2D_POINT_2F { x: cx, y: cy },
                radiusX: 2.3,
                radiusY: 2.3,
            },
            dot_brush,
        );
    }
}

/// Pushpin icon: smoothly rotates between 35° (unpinned) and 0° (pinned) using `pin_t` in [0, 1].
pub unsafe fn draw_pin_icon(
    rt: &ID2D1RenderTarget,
    cx: f32,
    cy: f32,
    pin_t: f32,
    brush: &ID2D1SolidColorBrush,
) {
    let pin_t = sanitize_range(pin_t, 0.0, 1.0, 0.0);
    let angle = 35.0 * (1.0 - pin_t);
    if angle.abs() > 0.05 {
        rt.SetTransform(&Matrix3x2::rotation(angle, cx, cy));
    }
    // Pin head bar
    rt.DrawLine(
        D2D_POINT_2F {
            x: cx - 3.6,
            y: cy - 5.2,
        },
        D2D_POINT_2F {
            x: cx + 3.6,
            y: cy - 5.2,
        },
        brush,
        1.5,
        None,
    );
    // Pin body
    let body = D2D1_ROUNDED_RECT {
        rect: D2D_RECT_F {
            left: cx - 2.6,
            top: cy - 4.8,
            right: cx + 2.6,
            bottom: cy + 0.6,
        },
        radiusX: 1.0,
        radiusY: 1.0,
    };
    if pin_t >= 0.5 {
        rt.FillRoundedRectangle(&body, brush);
    } else {
        rt.DrawRoundedRectangle(&body, brush, 1.3, None);
    }
    // Pin collar
    rt.DrawLine(
        D2D_POINT_2F {
            x: cx - 4.5,
            y: cy + 0.8,
        },
        D2D_POINT_2F {
            x: cx + 4.5,
            y: cy + 0.8,
        },
        brush,
        1.4,
        None,
    );
    // Needle
    rt.DrawLine(
        D2D_POINT_2F {
            x: cx,
            y: cy + 1.0,
        },
        D2D_POINT_2F {
            x: cx,
            y: cy + 5.8,
        },
        brush,
        1.4,
        None,
    );
    if angle.abs() > 0.05 {
        rt.SetTransform(&Matrix3x2::identity());
    }
}

pub unsafe fn draw_sliders_icon(
    rt: &ID2D1RenderTarget,
    cx: f32,
    cy: f32,
    brush: &ID2D1SolidColorBrush,
) {
    let rows = [(-4.0f32, -2.0f32), (0.0, 2.5), (4.0, -1.0)];
    for (dy, knob_dx) in rows {
        rt.DrawLine(
            D2D_POINT_2F {
                x: cx - 6.0,
                y: cy + dy,
            },
            D2D_POINT_2F {
                x: cx + 6.0,
                y: cy + dy,
            },
            brush,
            1.3,
            None,
        );
        rt.FillEllipse(
            &D2D1_ELLIPSE {
                point: D2D_POINT_2F {
                    x: cx + knob_dx,
                    y: cy + dy,
                },
                radiusX: 1.9,
                radiusY: 1.9,
            },
            brush,
        );
    }
}

pub unsafe fn draw_minimize_icon(
    rt: &ID2D1RenderTarget,
    cx: f32,
    cy: f32,
    brush: &ID2D1SolidColorBrush,
) {
    rt.DrawLine(
        D2D_POINT_2F {
            x: cx - 4.8,
            y: cy + 0.5,
        },
        D2D_POINT_2F {
            x: cx + 4.8,
            y: cy + 0.5,
        },
        brush,
        1.5,
        None,
    );
}

pub unsafe fn draw_close_icon(
    rt: &ID2D1RenderTarget,
    cx: f32,
    cy: f32,
    brush: &ID2D1SolidColorBrush,
) {
    let d = 4.4;
    rt.DrawLine(
        D2D_POINT_2F {
            x: cx - d,
            y: cy - d,
        },
        D2D_POINT_2F {
            x: cx + d,
            y: cy + d,
        },
        brush,
        1.5,
        None,
    );
    rt.DrawLine(
        D2D_POINT_2F {
            x: cx + d,
            y: cy - d,
        },
        D2D_POINT_2F {
            x: cx - d,
            y: cy + d,
        },
        brush,
        1.5,
        None,
    );
}

/// Minimal two-sheet copy icon (10x11) shown on hovered provider cards.
pub unsafe fn draw_copy_icon(
    rt: &ID2D1RenderTarget,
    cx: f32,
    cy: f32,
    brush: &ID2D1SolidColorBrush,
) {
    let front = D2D1_ROUNDED_RECT {
        rect: D2D_RECT_F {
            left: cx - 4.2,
            top: cy - 2.2,
            right: cx + 1.8,
            bottom: cy + 4.8,
        },
        radiusX: 1.2,
        radiusY: 1.2,
    };
    rt.DrawRoundedRectangle(&front, brush, 1.2, None);
    // Back sheet top & right edges
    rt.DrawLine(
        D2D_POINT_2F {
            x: cx - 1.8,
            y: cy - 4.4,
        },
        D2D_POINT_2F {
            x: cx + 4.0,
            y: cy - 4.4,
        },
        brush,
        1.2,
        None,
    );
    rt.DrawLine(
        D2D_POINT_2F {
            x: cx + 4.0,
            y: cy - 4.4,
        },
        D2D_POINT_2F {
            x: cx + 4.0,
            y: cy + 2.4,
        },
        brush,
        1.2,
        None,
    );
}

/// Tiny collapse/expand chevron smoothly rotating from 0° (expanded/down) to -90° (collapsed/right)
/// driven by `collapse_t` in [0.0, 1.0].
pub unsafe fn draw_chevron_icon(
    rt: &ID2D1RenderTarget,
    cx: f32,
    cy: f32,
    collapse_t: f32,
    brush: &ID2D1SolidColorBrush,
) {
    let angle = -90.0 * sanitize_range(collapse_t, 0.0, 1.0, 0.0);
    if angle.abs() > 0.05 {
        rt.SetTransform(&Matrix3x2::rotation(angle, cx, cy));
    }
    rt.DrawLine(
        D2D_POINT_2F {
            x: cx - 3.2,
            y: cy - 1.4,
        },
        D2D_POINT_2F {
            x: cx,
            y: cy + 2.0,
        },
        brush,
        1.3,
        None,
    );
    rt.DrawLine(
        D2D_POINT_2F {
            x: cx,
            y: cy + 2.0,
        },
        D2D_POINT_2F {
            x: cx + 3.2,
            y: cy - 1.4,
        },
        brush,
        1.3,
        None,
    );
    if angle.abs() > 0.05 {
        rt.SetTransform(&Matrix3x2::identity());
    }
}

/// Crisp left-pointing back chevron vertically centered for sub-view navigation pills.
pub unsafe fn draw_back_chevron(
    rt: &ID2D1RenderTarget,
    cx: f32,
    cy: f32,
    brush: &ID2D1SolidColorBrush,
) {
    rt.DrawLine(
        D2D_POINT_2F {
            x: cx + 1.8,
            y: cy - 3.4,
        },
        D2D_POINT_2F {
            x: cx - 1.8,
            y: cy,
        },
        brush,
        1.45,
        None,
    );
    rt.DrawLine(
        D2D_POINT_2F {
            x: cx - 1.8,
            y: cy,
        },
        D2D_POINT_2F {
            x: cx + 1.8,
            y: cy + 3.4,
        },
        brush,
        1.45,
        None,
    );
}

/// Tiny downward picker chevron used inside clickable Settings cycle pills.
pub unsafe fn draw_down_chevron_sm(
    rt: &ID2D1RenderTarget,
    cx: f32,
    cy: f32,
    brush: &ID2D1SolidColorBrush,
) {
    rt.DrawLine(
        D2D_POINT_2F {
            x: cx - 2.4,
            y: cy - 1.1,
        },
        D2D_POINT_2F {
            x: cx,
            y: cy + 1.4,
        },
        brush,
        1.15,
        None,
    );
    rt.DrawLine(
        D2D_POINT_2F {
            x: cx,
            y: cy + 1.4,
        },
        D2D_POINT_2F {
            x: cx + 2.4,
            y: cy - 1.1,
        },
        brush,
        1.15,
        None,
    );
}

/// Small magnifier icon for the live dashboard filter bar.
pub unsafe fn draw_search_icon(
    rt: &ID2D1RenderTarget,
    cx: f32,
    cy: f32,
    brush: &ID2D1SolidColorBrush,
) {
    rt.DrawEllipse(
        &D2D1_ELLIPSE {
            point: D2D_POINT_2F {
                x: cx - 1.2,
                y: cy - 1.2,
            },
            radiusX: 4.2,
            radiusY: 4.2,
        },
        brush,
        1.3,
        None,
    );
    rt.DrawLine(
        D2D_POINT_2F {
            x: cx + 1.8,
            y: cy + 1.8,
        },
        D2D_POINT_2F {
            x: cx + 5.4,
            y: cy + 5.4,
        },
        brush,
        1.4,
        None,
    );
}

#[allow(dead_code)]
struct GlyphCtx<'a> {
    rt: &'a ID2D1RenderTarget,
    cx: f32,
    cy: f32,
    u: f32,
    stroke: f32,
    brush: &'a ID2D1SolidColorBrush,
}

impl<'a> GlyphCtx<'a> {
    unsafe fn pt(&self, dx: f32, dy: f32) -> D2D_POINT_2F {
        D2D_POINT_2F {
            x: self.cx + dx * self.u,
            y: self.cy + dy * self.u,
        }
    }

    unsafe fn line(&self, x0: f32, y0: f32, x1: f32, y1: f32) {
        self.rt
            .DrawLine(self.pt(x0, y0), self.pt(x1, y1), self.brush, self.stroke, None);
    }

    unsafe fn polyline(&self, pts: &[(f32, f32)], closed: bool) {
        for pair in pts.windows(2) {
            self.line(pair[0].0, pair[0].1, pair[1].0, pair[1].1);
        }
        if closed && pts.len() >= 3 {
            let first = pts[0];
            let last = pts[pts.len() - 1];
            self.line(last.0, last.1, first.0, first.1);
        }
    }

    unsafe fn dot(&self, dx: f32, dy: f32, r: f32) {
        self.rt.FillEllipse(
            &D2D1_ELLIPSE {
                point: self.pt(dx, dy),
                radiusX: r * self.u,
                radiusY: r * self.u,
            },
            self.brush,
        );
    }

    unsafe fn ring(&self, dx: f32, dy: f32, rx: f32, ry: f32) {
        self.rt.DrawEllipse(
            &D2D1_ELLIPSE {
                point: self.pt(dx, dy),
                radiusX: rx * self.u,
                radiusY: ry * self.u,
            },
            self.brush,
            self.stroke,
            None,
        );
    }

    unsafe fn hexagon(&self, r: f32) {
        let h = r * 0.8660254;
        let v = r * 0.5;
        self.polyline(
            &[
                (0.0, -r),
                (h, -v),
                (h, v),
                (0.0, r),
                (-h, v),
                (-h, -v),
            ],
            true,
        );
    }
}

/// Crisp, minimal geometric Direct2D vector brand glyph centered at `(cx, cy)` inside `size` DIPs.
/// Every `ProviderId` has a dedicated 16px-20px-tuned vector mark (no generic fallback).
#[allow(dead_code)]
pub unsafe fn draw_provider_icon(
    rt: &ID2D1RenderTarget,
    id: ProviderId,
    cx: f32,
    cy: f32,
    size: f32,
    brush: &ID2D1SolidColorBrush,
) {
    if !cx.is_finite() || !cy.is_finite() || !size.is_finite() || size <= 0.0 {
        return;
    }
    let clamped = sanitize_range(size, 8.0, 48.0, 16.0);
    let g = GlyphCtx {
        rt,
        cx,
        cy,
        u: clamped * 0.42,
        stroke: (clamped * 0.082).clamp(1.1, 2.0),
        brush,
    };

    match id {
        ProviderId::Claude => {
            for deg in [0.0f32, 60.0, 120.0] {
                let rad = deg.to_radians();
                let (s, c) = (rad.sin() * 0.86, rad.cos() * 0.86);
                g.line(-c, -s, c, s);
            }
            g.dot(0.0, 0.0, 0.18);
        }
        ProviderId::Codex => {
            g.hexagon(0.86);
            g.polyline(&[(0.0, -0.48), (0.42, 0.24), (-0.42, 0.24)], true);
        }
        ProviderId::Antigravity => {
            g.polyline(&[(-0.72, 0.50), (0.0, -0.78), (0.72, 0.50)], false);
            g.line(-0.36, 0.72, 0.36, 0.72);
        }
        ProviderId::Copilot => {
            let visor = D2D1_ROUNDED_RECT {
                rect: D2D_RECT_F {
                    left: cx - 0.84 * g.u,
                    top: cy - 0.44 * g.u,
                    right: cx + 0.84 * g.u,
                    bottom: cy + 0.46 * g.u,
                },
                radiusX: 0.34 * g.u,
                radiusY: 0.34 * g.u,
            };
            rt.DrawRoundedRectangle(&visor, brush, g.stroke, None);
            g.dot(-0.34, 0.02, 0.15);
            g.dot(0.34, 0.02, 0.15);
        }
        ProviderId::GeminiCli => {
            g.polyline(
                &[
                    (0.0, -0.88),
                    (0.24, -0.24),
                    (0.88, 0.0),
                    (0.24, 0.24),
                    (0.0, 0.88),
                    (-0.24, 0.24),
                    (-0.88, 0.0),
                    (-0.24, -0.24),
                ],
                true,
            );
        }
        ProviderId::Kiro => {
            g.polyline(
                &[(0.0, -0.84), (0.74, -0.06), (0.0, 0.84), (-0.74, -0.06)],
                true,
            );
            g.line(-0.24, -0.22, -0.24, 0.08);
            g.line(0.24, -0.22, 0.24, 0.08);
        }
        ProviderId::Cline => {
            let frame = D2D1_ROUNDED_RECT {
                rect: D2D_RECT_F {
                    left: cx - 0.82 * g.u,
                    top: cy - 0.72 * g.u,
                    right: cx + 0.82 * g.u,
                    bottom: cy + 0.72 * g.u,
                },
                radiusX: 0.22 * g.u,
                radiusY: 0.22 * g.u,
            };
            rt.DrawRoundedRectangle(&frame, brush, g.stroke, None);
            g.polyline(&[(-0.48, -0.24), (-0.12, 0.02), (-0.48, 0.28)], false);
            g.line(0.04, 0.30, 0.48, 0.30);
        }
        ProviderId::MistralVibe => {
            g.polyline(
                &[
                    (-0.72, 0.62),
                    (-0.72, -0.62),
                    (-0.24, -0.62),
                    (-0.24, -0.10),
                    (0.24, -0.10),
                    (0.24, -0.62),
                    (0.72, -0.62),
                    (0.72, 0.62),
                ],
                false,
            );
            g.line(0.0, -0.10, 0.0, 0.50);
        }
        ProviderId::OpenCode => {
            g.polyline(&[(-0.34, -0.44), (-0.82, 0.0), (-0.34, 0.44)], false);
            g.polyline(&[(0.34, -0.44), (0.82, 0.0), (0.34, 0.44)], false);
            g.line(-0.14, 0.56, 0.14, -0.56);
        }
        ProviderId::Kilo => {
            g.line(-0.56, -0.72, -0.56, 0.72);
            g.polyline(&[(0.58, -0.72), (-0.40, 0.0), (0.58, 0.72)], false);
        }
        ProviderId::Cursor => {
            let r = 0.84;
            let h = r * 0.8660254;
            let v = r * 0.5;
            g.hexagon(r);
            g.line(0.0, 0.0, -h, -v);
            g.line(0.0, 0.0, h, -v);
            g.line(0.0, 0.0, 0.0, r);
        }
        ProviderId::OpenRouter => {
            let targets = [(0.66, -0.58), (0.76, 0.0), (0.66, 0.58)];
            g.dot(-0.68, 0.0, 0.17);
            for (tx, ty) in targets {
                g.line(-0.52, 0.0, tx, ty);
                g.dot(tx, ty, 0.15);
            }
        }
        ProviderId::DeepSeek => {
            g.polyline(
                &[
                    (-0.78, 0.24),
                    (-0.22, -0.64),
                    (0.12, -0.06),
                    (0.78, -0.30),
                    (0.36, 0.54),
                    (-0.42, 0.54),
                ],
                true,
            );
            g.dot(-0.22, 0.14, 0.13);
        }
        ProviderId::RooCode => {
            g.polyline(
                &[(-0.70, 0.42), (0.08, -0.68), (0.74, 0.34), (0.12, -0.18)],
                true,
            );
            g.dot(0.0, 0.54, 0.15);
        }
        ProviderId::Moonshot => {
            g.polyline(
                &[
                    (-0.14, -0.74),
                    (-0.64, -0.34),
                    (-0.64, 0.34),
                    (-0.14, 0.74),
                    (-0.30, 0.0),
                ],
                true,
            );
            g.dot(0.48, -0.26, 0.16);
        }
        ProviderId::SiliconFlow => {
            let chip = D2D1_ROUNDED_RECT {
                rect: D2D_RECT_F {
                    left: cx - 0.54 * g.u,
                    top: cy - 0.54 * g.u,
                    right: cx + 0.54 * g.u,
                    bottom: cy + 0.54 * g.u,
                },
                radiusX: 0.16 * g.u,
                radiusY: 0.16 * g.u,
            };
            rt.DrawRoundedRectangle(&chip, brush, g.stroke, None);
            for p in [-0.24, 0.24] {
                g.line(p, -0.84, p, -0.54);
                g.line(p, 0.54, p, 0.84);
                g.line(-0.84, p, -0.54, p);
                g.line(0.54, p, 0.84, p);
            }
            g.dot(0.0, 0.0, 0.16);
        }
        ProviderId::Zai => {
            g.polyline(
                &[(-0.64, -0.62), (0.64, -0.62), (-0.64, 0.62), (0.64, 0.62)],
                false,
            );
            g.dot(-0.64, -0.62, 0.14);
            g.dot(0.64, 0.62, 0.14);
        }
        ProviderId::Synthetic => {
            g.hexagon(0.84);
            g.polyline(&[(0.0, -0.44), (0.44, 0.0), (0.0, 0.44), (-0.44, 0.0)], true);
            g.dot(0.0, 0.0, 0.14);
        }
        ProviderId::Novita => {
            g.ring(0.0, 0.0, 0.84, 0.84);
            g.polyline(
                &[(-0.42, 0.46), (-0.42, -0.46), (0.42, 0.46), (0.42, -0.46)],
                false,
            );
        }
        ProviderId::Venice => {
            g.polyline(&[(-0.74, -0.58), (0.0, 0.72), (0.74, -0.58)], false);
            g.polyline(&[(-0.34, -0.58), (0.0, 0.08), (0.34, -0.58)], false);
        }
        ProviderId::NanoGpt => {
            g.dot(0.0, 0.0, 0.20);
            for angle in [42.0f32, -42.0] {
                rt.SetTransform(&Matrix3x2::rotation(angle, cx, cy));
                g.ring(0.0, 0.0, 0.86, 0.34);
            }
            rt.SetTransform(&Matrix3x2::identity());
        }
        ProviderId::Chutes => {
            g.polyline(&[(-0.68, -0.62), (0.0, -0.04), (0.68, -0.62)], false);
            g.polyline(&[(-0.68, 0.04), (0.0, 0.62), (0.68, 0.04)], false);
        }
        ProviderId::MiniMax => {
            g.polyline(
                &[
                    (-0.82, 0.44),
                    (-0.42, -0.62),
                    (0.0, 0.14),
                    (0.42, -0.62),
                    (0.82, 0.44),
                ],
                false,
            );
            g.line(-0.82, 0.68, 0.82, 0.68);
        }
        ProviderId::Requesty => {
            g.line(-0.80, 0.0, -0.14, 0.0);
            g.line(-0.14, 0.0, 0.64, -0.52);
            g.line(-0.14, 0.0, 0.64, 0.52);
            g.dot(-0.14, 0.0, 0.16);
            g.dot(0.64, -0.52, 0.16);
            g.dot(0.64, 0.52, 0.16);
        }
        ProviderId::Hyperbolic => {
            g.polyline(&[(-0.70, -0.64), (-0.22, 0.0), (-0.70, 0.64)], false);
            g.polyline(&[(0.70, -0.64), (0.22, 0.0), (0.70, 0.64)], false);
            g.line(-0.22, 0.0, 0.22, 0.0);
            g.dot(0.0, -0.52, 0.13);
            g.dot(0.0, 0.52, 0.13);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn sanitize_range_clamps_and_handles_non_finite() {
        assert_eq!(sanitize_range(16.0, 8.0, 48.0, 16.0), 16.0);
        assert_eq!(sanitize_range(4.0, 8.0, 48.0, 16.0), 8.0);
        assert_eq!(sanitize_range(99.0, 8.0, 48.0, 16.0), 48.0);
        assert_eq!(sanitize_range(f32::NAN, 8.0, 48.0, 16.0), 16.0);
        assert_eq!(sanitize_range(f32::INFINITY, 8.0, 48.0, 16.0), 16.0);
    }
}
