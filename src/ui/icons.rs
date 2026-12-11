//! Crisp vector icons rendered via Direct2D with cached device-independent path geometries.
use windows::Foundation::Numerics::Matrix3x2;
use windows::Win32::Graphics::Direct2D::Common::{
    D2D1_FIGURE_BEGIN_FILLED, D2D1_FIGURE_BEGIN_HOLLOW, D2D1_FIGURE_END_CLOSED,
    D2D1_FIGURE_END_OPEN, D2D_POINT_2F, D2D_RECT_F, D2D_SIZE_F,
};
use windows::Win32::Graphics::Direct2D::{
    ID2D1DCRenderTarget, ID2D1Factory, ID2D1PathGeometry, ID2D1SolidColorBrush, D2D1_ARC_SEGMENT,
    D2D1_ARC_SIZE_LARGE, D2D1_ELLIPSE, D2D1_ROUNDED_RECT, D2D1_SWEEP_DIRECTION_CLOCKWISE,
};

/// Device-independent vector geometries built once at startup (eliminates per-frame COM churn).
pub struct IconGeometries {
    refresh_ring: ID2D1PathGeometry,
    refresh_head: ID2D1PathGeometry,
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
            })
        }
    }

    pub unsafe fn draw_refresh(
        &self,
        rt: &ID2D1DCRenderTarget,
        cx: f32,
        cy: f32,
        angle_deg: f32,
        brush: &ID2D1SolidColorBrush,
    ) {
        let mut transform = Matrix3x2::translation(cx, cy);
        if angle_deg != 0.0 {
            transform = Matrix3x2::rotation(angle_deg, 0.0, 0.0) * transform;
        }
        rt.SetTransform(&transform);
        rt.DrawGeometry(&self.refresh_ring, brush, 1.5, None);
        rt.FillGeometry(&self.refresh_head, brush, None);
        rt.SetTransform(&Matrix3x2::identity());
    }
}

/// Pushpin icon: tilted 35° when unpinned, upright & solid when pinned on top.
pub unsafe fn draw_pin_icon(
    rt: &ID2D1DCRenderTarget,
    cx: f32,
    cy: f32,
    pinned: bool,
    brush: &ID2D1SolidColorBrush,
) {
    if !pinned {
        rt.SetTransform(&Matrix3x2::rotation(35.0, cx, cy));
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
    if pinned {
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
    if !pinned {
        rt.SetTransform(&Matrix3x2::identity());
    }
}

pub unsafe fn draw_sliders_icon(
    rt: &ID2D1DCRenderTarget,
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
    rt: &ID2D1DCRenderTarget,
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
    rt: &ID2D1DCRenderTarget,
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
    rt: &ID2D1DCRenderTarget,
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

/// Tiny collapse/expand chevron (right-pointing when collapsed, down-pointing when expanded).
pub unsafe fn draw_chevron_icon(
    rt: &ID2D1DCRenderTarget,
    cx: f32,
    cy: f32,
    collapsed: bool,
    brush: &ID2D1SolidColorBrush,
) {
    if collapsed {
        rt.DrawLine(
            D2D_POINT_2F {
                x: cx - 1.6,
                y: cy - 3.2,
            },
            D2D_POINT_2F {
                x: cx + 2.0,
                y: cy,
            },
            brush,
            1.3,
            None,
        );
        rt.DrawLine(
            D2D_POINT_2F {
                x: cx + 2.0,
                y: cy,
            },
            D2D_POINT_2F {
                x: cx - 1.6,
                y: cy + 3.2,
            },
            brush,
            1.3,
            None,
        );
    } else {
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
    }
}

/// Small magnifier icon for the live dashboard filter bar.
pub unsafe fn draw_search_icon(
    rt: &ID2D1DCRenderTarget,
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
            radiusX: 3.6,
            radiusY: 3.6,
        },
        brush,
        1.3,
        None,
    );
    rt.DrawLine(
        D2D_POINT_2F {
            x: cx + 1.5,
            y: cy + 1.5,
        },
        D2D_POINT_2F {
            x: cx + 4.4,
            y: cy + 4.4,
        },
        brush,
        1.4,
        None,
    );
}
