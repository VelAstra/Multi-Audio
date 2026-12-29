use crate::core::types::{CaptureModeStatus, MIN_DB_X10};
use crate::ui::controls::{
    ControlId, ControlNode, DeviceCardVisualState, DeviceRowState, DipRect, UiState,
};
use crate::ui::theme::{ThemeKind, ThemePalette};
use windows::core::{w, Interface, HRESULT};
use windows::Win32::Foundation::{D2DERR_RECREATE_TARGET, HWND, RECT};
use windows::Win32::Graphics::Direct2D::Common::{
    D2D1_ALPHA_MODE_PREMULTIPLIED, D2D1_BEZIER_SEGMENT, D2D1_COLOR_F, D2D1_FIGURE_BEGIN_HOLLOW,
    D2D1_FIGURE_END_OPEN, D2D1_GRADIENT_STOP, D2D1_PIXEL_FORMAT, D2D_POINT_2F, D2D_RECT_F,
    D2D_SIZE_F, D2D_SIZE_U,
};
use windows::Win32::Graphics::Direct2D::{
    D2D1CreateFactory, ID2D1Brush, ID2D1Factory, ID2D1GradientStopCollection,
    ID2D1HwndRenderTarget, ID2D1LinearGradientBrush, ID2D1SolidColorBrush,
    D2D1_ANTIALIAS_MODE_ALIASED, D2D1_ARC_SEGMENT, D2D1_ARC_SIZE_SMALL, D2D1_CAP_STYLE_ROUND,
    D2D1_DRAW_TEXT_OPTIONS_CLIP, D2D1_ELLIPSE, D2D1_EXTEND_MODE_CLAMP,
    D2D1_FACTORY_TYPE_SINGLE_THREADED, D2D1_GAMMA_2_2, D2D1_HWND_RENDER_TARGET_PROPERTIES,
    D2D1_LINEAR_GRADIENT_BRUSH_PROPERTIES, D2D1_PRESENT_OPTIONS_NONE,
    D2D1_RENDER_TARGET_PROPERTIES, D2D1_RENDER_TARGET_TYPE_DEFAULT, D2D1_ROUNDED_RECT,
    D2D1_STROKE_STYLE_PROPERTIES, D2D1_SWEEP_DIRECTION_CLOCKWISE,
};
use windows::Win32::Graphics::DirectWrite::{
    DWriteCreateFactory, IDWriteFactory, IDWriteTextFormat, DWRITE_FACTORY_TYPE_SHARED,
    DWRITE_FONT_STRETCH_NORMAL, DWRITE_FONT_STYLE_NORMAL, DWRITE_FONT_WEIGHT_BOLD,
    DWRITE_FONT_WEIGHT_NORMAL, DWRITE_FONT_WEIGHT_SEMI_BOLD, DWRITE_MEASURING_MODE_NATURAL,
    DWRITE_PARAGRAPH_ALIGNMENT_CENTER, DWRITE_TEXT_ALIGNMENT_CENTER, DWRITE_TEXT_ALIGNMENT_LEADING,
    DWRITE_TEXT_ALIGNMENT_TRAILING, DWRITE_TRIMMING, DWRITE_TRIMMING_GRANULARITY_CHARACTER,
    DWRITE_WORD_WRAPPING_NO_WRAP,
};
use windows::Win32::Graphics::Dxgi::Common::DXGI_FORMAT_B8G8R8A8_UNORM;
use windows::Win32::UI::WindowsAndMessaging::GetClientRect;

struct TextFormats {
    title: IDWriteTextFormat,
    body_bold: IDWriteTextFormat,
    small: IDWriteTextFormat,
    small_bold: IDWriteTextFormat,
    small_bold_left: IDWriteTextFormat,
    center: IDWriteTextFormat,
    right_small: IDWriteTextFormat,
    mono_small: IDWriteTextFormat,
    mono_center: IDWriteTextFormat,
    mono_right: IDWriteTextFormat,
}

pub struct D2dRenderer {
    d2d_factory: ID2D1Factory,
    target: Option<ID2D1HwndRenderTarget>,
    formats: TextFormats,
    dpi: f32,
}

impl D2dRenderer {
    pub fn new(dpi: u32) -> Result<Self, String> {
        unsafe {
            let d2d_factory: ID2D1Factory =
                D2D1CreateFactory(D2D1_FACTORY_TYPE_SINGLE_THREADED, None)
                    .map_err(|e| format!("D2D1CreateFactory failed: {e}"))?;
            let dwrite_factory: IDWriteFactory = DWriteCreateFactory(DWRITE_FACTORY_TYPE_SHARED)
                .map_err(|e| format!("DWriteCreateFactory failed: {e}"))?;

            let formats = create_text_formats(&dwrite_factory)
                .map_err(|e| format!("Failed to create DirectWrite formats: {e}"))?;

            Ok(Self {
                d2d_factory,
                target: None,
                formats,
                dpi: (dpi.max(96)) as f32,
            })
        }
    }

    pub fn set_dpi(&mut self, dpi: u32) {
        self.dpi = (dpi.max(96)) as f32;
        if let Some(target) = &self.target {
            unsafe {
                target.SetDpi(self.dpi, self.dpi);
            }
        }
    }

    pub fn resize(&mut self, width_px: u32, height_px: u32) {
        if width_px == 0 || height_px == 0 {
            return;
        }
        if let Some(target) = &self.target {
            let size = D2D_SIZE_U {
                width: width_px,
                height: height_px,
            };
            unsafe {
                if target.Resize(&size).is_err() {
                    self.target = None;
                }
            }
        }
    }

    fn ensure_target(&mut self, hwnd: HWND) -> Result<ID2D1HwndRenderTarget, String> {
        if let Some(target) = &self.target {
            return Ok(target.clone());
        }
        unsafe {
            let mut rc = RECT::default();
            let _ = GetClientRect(hwnd, &mut rc);
            let width = (rc.right - rc.left).max(1) as u32;
            let height = (rc.bottom - rc.top).max(1) as u32;

            let rt_props = D2D1_RENDER_TARGET_PROPERTIES {
                r#type: D2D1_RENDER_TARGET_TYPE_DEFAULT,
                pixelFormat: D2D1_PIXEL_FORMAT {
                    format: DXGI_FORMAT_B8G8R8A8_UNORM,
                    alphaMode: D2D1_ALPHA_MODE_PREMULTIPLIED,
                },
                dpiX: self.dpi,
                dpiY: self.dpi,
                ..Default::default()
            };
            let hwnd_props = D2D1_HWND_RENDER_TARGET_PROPERTIES {
                hwnd,
                pixelSize: D2D_SIZE_U { width, height },
                presentOptions: D2D1_PRESENT_OPTIONS_NONE,
            };

            let target = self
                .d2d_factory
                .CreateHwndRenderTarget(&rt_props, &hwnd_props)
                .map_err(|e| format!("CreateHwndRenderTarget failed: {e}"))?;
            target.SetDpi(self.dpi, self.dpi);
            self.target = Some(target.clone());
            Ok(target)
        }
    }

    pub fn render(&mut self, hwnd: HWND, state: &UiState, palette: &ThemePalette) {
        let Ok(rt) = self.ensure_target(hwnd) else {
            return;
        };

        unsafe {
            rt.BeginDraw();
            rt.Clear(Some(&palette.window_bg));

            let _ = self.draw_scene(&rt, state, palette);

            if let Err(err) = rt.EndDraw(None, None) {
                if err.code() == D2DERR_RECREATE_TARGET {
                    self.target = None;
                }
            }
        }
    }

    unsafe fn draw_scene(
        &self,
        rt: &ID2D1HwndRenderTarget,
        state: &UiState,
        p: &ThemePalette,
    ) -> windows::core::Result<()> {
        let w = state.viewport_w_dip;
        let h = state.viewport_h_dip;

        let rt_ref: &windows::Win32::Graphics::Direct2D::ID2D1RenderTarget = rt;
        let brush_header = create_solid_color_brush(rt_ref, &p.header_bg)?;
        let brush_status = create_solid_color_brush(rt_ref, &p.status_bg)?;
        let brush_card = create_solid_color_brush(rt_ref, &p.card_bg)?;
        let brush_card_dim = create_solid_color_brush(rt_ref, &p.card_bg_dim)?;
        let brush_border = create_solid_color_brush(rt_ref, &p.card_border)?;
        let brush_ctrl = create_solid_color_brush(rt_ref, &p.control_bg)?;
        let brush_ctrl_hover = create_solid_color_brush(rt_ref, &p.control_hover)?;
        let brush_ctrl_border = create_solid_color_brush(rt_ref, &p.control_border)?;
        let brush_text = create_solid_color_brush(rt_ref, &p.text_primary)?;
        let brush_text_dim = create_solid_color_brush(rt_ref, &p.text_secondary)?;
        let brush_text_accent = create_solid_color_brush(rt_ref, &p.text_on_accent)?;
        let brush_accent = create_solid_color_brush(rt_ref, &p.accent)?;
        let brush_accent_soft = create_solid_color_brush(rt_ref, &p.accent_soft)?;
        let brush_success = create_solid_color_brush(rt_ref, &p.success)?;
        let brush_warning = create_solid_color_brush(rt_ref, &p.warning)?;
        let brush_danger = create_solid_color_brush(rt_ref, &p.danger)?;
        let brush_meter_track = create_solid_color_brush(rt_ref, &p.meter_track)?;
        let brush_meter_low = create_solid_color_brush(rt_ref, &p.meter_low)?;
        let brush_meter_mid = create_solid_color_brush(rt_ref, &p.meter_mid)?;
        let brush_focus = create_solid_color_brush(rt_ref, &p.focus_ring)?;
        let brush_scroll_track = create_solid_color_brush(rt_ref, &p.scrollbar_track)?;
        let brush_scroll_thumb = create_solid_color_brush(rt_ref, &p.scrollbar_thumb)?;

        let is_hc = p.kind == ThemeKind::HighContrast;
        let accent_stops = accent_gradient_stops(p);
        let grad_header_bar = create_linear_gradient_brush(
            rt_ref,
            D2D_POINT_2F { x: 0.0, y: 0.0 },
            D2D_POINT_2F {
                x: w.max(100.0),
                y: 0.0,
            },
            &accent_stops,
        )?;

        // 1. Header background & title
        rt.FillRectangle(&d2d_rect(0.0, 0.0, w, 52.0), &brush_header);
        rt.FillRectangle(&d2d_rect(0.0, 51.0, w, 52.0), &brush_border);
        if is_hc {
            rt.FillRectangle(&d2d_rect(0.0, 0.0, w, 2.5), &brush_accent);
        } else {
            rt.FillRectangle(&d2d_rect(0.0, 0.0, w, 2.5), &grad_header_bar);
        }

        // Vector acoustic fan-out brand emblem (16..42, 13..39)
        draw_brand_emblem_vector(
            &self.d2d_factory,
            rt,
            16.0,
            13.0,
            26.0,
            p,
            &brush_accent,
            &brush_text_accent,
        )?;
        draw_text(
            rt,
            "Multi-Audio",
            &self.formats.title,
            d2d_rect(52.0, 8.0, 260.0, 30.0),
            &brush_text,
        );
        draw_text(
            rt,
            "Simultaneous Windows Multi-Device Router",
            &self.formats.small,
            d2d_rect(52.0, 28.0, 340.0, 46.0),
            &brush_text_dim,
        );

        // Header buttons
        if let Some(ctrl) = state.control_by_id(ControlId::MasterMute) {
            let bg = if state.config.master_muted {
                &brush_danger
            } else if state.hovered == Some(ctrl.id) {
                &brush_ctrl_hover
            } else {
                &brush_ctrl
            };
            let fg = if state.config.master_muted {
                &brush_text_accent
            } else {
                &brush_text
            };
            draw_button(
                rt,
                ctrl.rect,
                &ctrl.name,
                &self.formats.small_bold,
                bg,
                &brush_ctrl_border,
                fg,
            );
        }
        if let Some(ctrl) = state.control_by_id(ControlId::HideToTray) {
            let bg = if state.hovered == Some(ctrl.id) {
                &brush_ctrl_hover
            } else {
                &brush_ctrl
            };
            draw_button(
                rt,
                ctrl.rect,
                "Hide",
                &self.formats.small_bold,
                bg,
                &brush_ctrl_border,
                &brush_text,
            );
        }

        // 2. Capture Status Bar (52..88)
        let is_capture_err = matches!(state.capture_mode, CaptureModeStatus::Error { .. });
        let status_bg = if is_capture_err {
            &brush_card_dim
        } else {
            &brush_status
        };
        rt.FillRectangle(&d2d_rect(0.0, 52.0, w, 88.0), status_bg);
        rt.FillRectangle(&d2d_rect(0.0, 87.0, w, 88.0), &brush_border);

        let (dot_brush, status_str) = match state.capture_mode {
            CaptureModeStatus::ProcessLoopbackActive { excluded_pid } => (
                &brush_success,
                format!(
                    "Capture: Process Loopback (Self-Excluded PID {excluded_pid})  |  {:.1} kHz",
                    (state.src_sample_rate_hz as f32) / 1000.0
                ),
            ),
            CaptureModeStatus::EndpointLoopbackFallback { .. } => (
                &brush_warning,
                format!(
                    "Capture: Endpoint Loopback Fallback (Feedback Guard Active)  |  {:.1} kHz",
                    (state.src_sample_rate_hz as f32) / 1000.0
                ),
            ),
            CaptureModeStatus::Error { hresult } => (
                &brush_danger,
                format!(
                    "Capture Error (0x{hresult:08X}): Windows audio capture stopped. Click Retry Capture."
                ),
            ),
        };
        rt.FillEllipse(
            &D2D1_ELLIPSE {
                point: D2D_POINT_2F { x: 22.0, y: 70.0 },
                radiusX: 4.5,
                radiusY: 4.5,
            },
            dot_brush,
        );
        let (status_rect, master_peak_rect) = status_strip_rects(w, is_capture_err);
        draw_text(
            rt,
            &status_str,
            &self.formats.small,
            to_d2d_rect(status_rect),
            if is_capture_err {
                &brush_danger
            } else {
                &brush_text
            },
        );
        if is_capture_err {
            if let Some(ctrl) = state.control_by_id(ControlId::RetryCapture) {
                let bg = if state.hovered == Some(ctrl.id) {
                    &brush_danger
                } else {
                    &brush_accent_soft
                };
                draw_button(
                    rt,
                    ctrl.rect,
                    "Retry Capture",
                    &self.formats.small_bold,
                    bg,
                    &brush_danger,
                    &brush_text,
                );
            }
        } else {
            let master_db = format_db(state.master_peak_db_x10);
            draw_text(
                rt,
                &format!("Master Peak: {master_db}"),
                &self.formats.mono_right,
                to_d2d_rect(master_peak_rect),
                &brush_text_dim,
            );
        }

        // 3. Profile Bar (88..126)
        draw_text(
            rt,
            "Profile:",
            &self.formats.body_bold,
            d2d_rect(16.0, 93.0, 74.0, 121.0),
            &brush_text,
        );
        if let Some(ctrl) = state.control_by_id(ControlId::ProfileDropdown) {
            let profile_name = state
                .active_profile()
                .map(|pr| pr.name.as_str())
                .unwrap_or("Default");
            let label = if state.profile_dirty {
                format!("{profile_name} *")
            } else {
                profile_name.to_string()
            };
            let bg = if state.hovered == Some(ctrl.id) {
                &brush_ctrl_hover
            } else {
                &brush_ctrl
            };
            let rr = D2D1_ROUNDED_RECT {
                rect: to_d2d_rect(ctrl.rect),
                radiusX: 5.0,
                radiusY: 5.0,
            };
            rt.FillRoundedRectangle(&rr, bg);
            rt.DrawRoundedRectangle(&rr, &brush_ctrl_border, 1.0, None);
            draw_text(
                rt,
                &label,
                &self.formats.small_bold_left,
                d2d_rect(
                    ctrl.rect.left + 10.0,
                    ctrl.rect.top,
                    ctrl.rect.right - 22.0,
                    ctrl.rect.bottom,
                ),
                &brush_text,
            );
            draw_text(
                rt,
                "v",
                &self.formats.center,
                d2d_rect(
                    ctrl.rect.right - 22.0,
                    ctrl.rect.top,
                    ctrl.rect.right - 4.0,
                    ctrl.rect.bottom,
                ),
                &brush_text_dim,
            );
        }
        for (id, text) in [
            (ControlId::ProfileSave, "Save"),
            (ControlId::ProfileNew, "New"),
            (ControlId::ProfileDelete, "Delete"),
        ] {
            if let Some(ctrl) = state.control_by_id(id) {
                let bg = if !ctrl.enabled {
                    &brush_card_dim
                } else if state.hovered == Some(ctrl.id) {
                    &brush_ctrl_hover
                } else {
                    &brush_ctrl
                };
                let fg = if ctrl.enabled {
                    &brush_text
                } else {
                    &brush_text_dim
                };
                draw_button(
                    rt,
                    ctrl.rect,
                    text,
                    &self.formats.small_bold,
                    bg,
                    &brush_ctrl_border,
                    fg,
                );
            }
        }

        // 4. Section summary (126..154)
        let active_cnt = state.active_streaming_count();
        let bt_cnt = state.active_bt_count();
        let bt_note = if bt_cnt >= 2 {
            format!(" · {bt_cnt} BT devices (concurrent radio jitter cushion)")
        } else if bt_cnt == 1 {
            " · 1 BT device (80 ms cushion)".to_string()
        } else {
            String::new()
        };
        let (devices_header_rect, status_notice_rect) = devices_header_rects(w);
        draw_text(
            rt,
            &format!("OUTPUT DEVICES ({active_cnt} active{bt_note})"),
            &self.formats.small_bold_left,
            to_d2d_rect(devices_header_rect),
            &brush_text_dim,
        );
        if let Some(notice) = &state.status_notice {
            draw_text(
                rt,
                notice,
                &self.formats.right_small,
                to_d2d_rect(status_notice_rect),
                &brush_accent,
            );
        }

        // 5. Scrollable Device Cards
        let clip_rect = to_d2d_rect(state.list_viewport);
        rt.PushAxisAlignedClip(&clip_rect, D2D1_ANTIALIAS_MODE_ALIASED);

        if state.rows.is_empty() {
            let empty_rr = D2D1_ROUNDED_RECT {
                rect: d2d_rect(
                    state.list_viewport.left,
                    state.list_viewport.top + 8.0,
                    state.list_viewport.right,
                    state.list_viewport.top + 84.0,
                ),
                radiusX: 8.0,
                radiusY: 8.0,
            };
            rt.FillRoundedRectangle(&empty_rr, &brush_card_dim);
            rt.DrawRoundedRectangle(&empty_rr, &brush_border, 1.0, None);
            draw_text(
                rt,
                "No active audio playback devices detected. Connect speakers or headphones.",
                &self.formats.center,
                empty_rr.rect,
                &brush_text_dim,
            );
        } else {
            for (idx, row) in state.rows.iter().enumerate() {
                if row.card_rect.bottom < state.list_viewport.top
                    || row.card_rect.top > state.list_viewport.bottom
                {
                    continue;
                }
                draw_device_card(
                    rt,
                    &self.formats,
                    state,
                    idx,
                    row,
                    p,
                    &CardBrushes {
                        card: &brush_card,
                        card_dim: &brush_card_dim,
                        border: &brush_border,
                        ctrl: &brush_ctrl,
                        ctrl_hover: &brush_ctrl_hover,
                        ctrl_border: &brush_ctrl_border,
                        text: &brush_text,
                        text_dim: &brush_text_dim,
                        text_accent: &brush_text_accent,
                        accent: &brush_accent,
                        accent_soft: &brush_accent_soft,
                        success: &brush_success,
                        warning: &brush_warning,
                        danger: &brush_danger,
                        meter_track: &brush_meter_track,
                        meter_low: &brush_meter_low,
                        meter_mid: &brush_meter_mid,
                    },
                );
            }
        }

        // Draw keyboard focus ring inside clipped viewport for device controls
        if state.focus_via_keyboard {
            if let Some(focused_id) = state.focused {
                if is_device_control(focused_id) {
                    if let Some(ctrl) = state.control_by_id(focused_id) {
                        draw_focus_ring(rt, ctrl.rect, &brush_focus);
                    }
                }
            }
        }

        rt.PopAxisAlignedClip();

        // Scrollbar
        if let (Some(track), Some(thumb)) = (state.scrollbar_track, state.scrollbar_thumb) {
            let track_rr = D2D1_ROUNDED_RECT {
                rect: to_d2d_rect(track),
                radiusX: 4.0,
                radiusY: 4.0,
            };
            let thumb_rr = D2D1_ROUNDED_RECT {
                rect: to_d2d_rect(thumb),
                radiusX: 4.0,
                radiusY: 4.0,
            };
            rt.FillRoundedRectangle(&track_rr, &brush_scroll_track);
            rt.FillRoundedRectangle(&thumb_rr, &brush_scroll_thumb);
        }

        // 6. Footer (h - 42 .. h)
        rt.FillRectangle(&d2d_rect(0.0, h - 42.0, w, h), &brush_header);
        rt.FillRectangle(&d2d_rect(0.0, h - 42.0, w, h - 41.0), &brush_border);

        for id in [
            ControlId::StartWithWindows,
            ControlId::MinimizeToTrayOnClose,
        ] {
            if let Some(ctrl) = state.control_by_id(id) {
                draw_checkbox(
                    rt,
                    ctrl,
                    &self.formats.small,
                    &brush_ctrl,
                    &brush_ctrl_border,
                    &brush_accent,
                    &brush_text,
                    &brush_text_accent,
                );
            }
        }

        // Non-device keyboard focus ring
        if state.focus_via_keyboard {
            if let Some(focused_id) = state.focused {
                if !is_device_control(focused_id) {
                    if let Some(ctrl) = state.control_by_id(focused_id) {
                        draw_focus_ring(rt, ctrl.rect, &brush_focus);
                    }
                }
            }
        }

        Ok(())
    }
}

struct CardBrushes<'a> {
    card: &'a ID2D1SolidColorBrush,
    card_dim: &'a ID2D1SolidColorBrush,
    border: &'a ID2D1SolidColorBrush,
    ctrl: &'a ID2D1SolidColorBrush,
    ctrl_hover: &'a ID2D1SolidColorBrush,
    ctrl_border: &'a ID2D1SolidColorBrush,
    text: &'a ID2D1SolidColorBrush,
    text_dim: &'a ID2D1SolidColorBrush,
    text_accent: &'a ID2D1SolidColorBrush,
    accent: &'a ID2D1SolidColorBrush,
    accent_soft: &'a ID2D1SolidColorBrush,
    success: &'a ID2D1SolidColorBrush,
    warning: &'a ID2D1SolidColorBrush,
    danger: &'a ID2D1SolidColorBrush,
    meter_track: &'a ID2D1SolidColorBrush,
    meter_low: &'a ID2D1SolidColorBrush,
    meter_mid: &'a ID2D1SolidColorBrush,
}

unsafe fn draw_device_card(
    rt: &ID2D1HwndRenderTarget,
    formats: &TextFormats,
    state: &UiState,
    idx: usize,
    row: &DeviceRowState,
    palette: &ThemePalette,
    b: &CardBrushes<'_>,
) {
    let vis = row.visual_state();
    let is_hc = palette.kind == ThemeKind::HighContrast;
    let dimmed = !row.is_online
        || !row.enabled
        || matches!(vis, DeviceCardVisualState::BlockedByFeedbackGuard);
    let card_rr = D2D1_ROUNDED_RECT {
        rect: to_d2d_rect(row.card_rect),
        radiusX: 8.0,
        radiusY: 8.0,
    };
    rt.FillRoundedRectangle(&card_rr, if dimmed { b.card_dim } else { b.card });
    let border_brush = match vis {
        DeviceCardVisualState::ActiveStreaming => b.accent,
        DeviceCardVisualState::BlockedByFeedbackGuard
        | DeviceCardVisualState::DeviceError { .. } => b.danger,
        DeviceCardVisualState::HfpQualityWarning | DeviceCardVisualState::Reconnecting { .. } => {
            b.warning
        }
        _ => b.border,
    };
    rt.DrawRoundedRectangle(&card_rr, border_brush, 1.0, None);

    if matches!(vis, DeviceCardVisualState::ActiveStreaming) && !is_hc {
        let rt_ref: &windows::Win32::Graphics::Direct2D::ID2D1RenderTarget = rt;
        let accent_stops = accent_gradient_stops(palette);
        if let Ok(rail_grad) = create_linear_gradient_brush(
            rt_ref,
            D2D_POINT_2F {
                x: row.card_rect.left,
                y: row.card_rect.bottom,
            },
            D2D_POINT_2F {
                x: row.card_rect.left,
                y: row.card_rect.top,
            },
            &accent_stops,
        ) {
            let rail = D2D1_ROUNDED_RECT {
                rect: d2d_rect(
                    row.card_rect.left + 1.5,
                    row.card_rect.top + 8.0,
                    row.card_rect.left + 4.5,
                    row.card_rect.bottom - 8.0,
                ),
                radiusX: 1.5,
                radiusY: 1.5,
            };
            rt.FillRoundedRectangle(&rail, &rail_grad);
        }
    }

    if !row.is_online {
        // Offline saved card
        let badge_rect = DipRect::new(
            row.card_rect.left + 12.0,
            row.card_rect.top + 18.0,
            row.card_rect.left + 94.0,
            row.card_rect.top + 42.0,
        );
        draw_pill(
            rt,
            badge_rect,
            "OFFLINE",
            &formats.small_bold,
            b.ctrl,
            b.text_dim,
        );
        draw_text(
            rt,
            &row.friendly_name,
            &formats.body_bold,
            d2d_rect(
                row.card_rect.left + 104.0,
                row.card_rect.top + 10.0,
                row.card_rect.right - 146.0,
                row.card_rect.top + 32.0,
            ),
            b.text_dim,
        );
        draw_text(
            rt,
            &format!(
                "Saved in profile (Vol: {}%, Delay: {} ms) - auto-attaches on reconnect",
                row.volume_percent, row.delay_ms
            ),
            &formats.small,
            d2d_rect(
                row.card_rect.left + 104.0,
                row.card_rect.top + 33.0,
                row.card_rect.right - 146.0,
                row.card_rect.top + 54.0,
            ),
            b.text_dim,
        );
        if let Some(ctrl) = state.control_by_id(ControlId::DeviceRemoveOffline(idx)) {
            let bg = if state.hovered == Some(ctrl.id) {
                b.ctrl_hover
            } else {
                b.ctrl
            };
            draw_button(
                rt,
                ctrl.rect,
                "Remove",
                &formats.small_bold,
                bg,
                b.ctrl_border,
                b.text,
            );
        }
        return;
    }

    // Row 1: Enable checkbox + Transport badge + Friendly Name + Format + State Badge
    if let Some(ctrl) = state.control_by_id(ControlId::DeviceEnable(idx)) {
        draw_checkbox_box(
            rt,
            ctrl.rect,
            ctrl.checked,
            ctrl.enabled,
            b.ctrl,
            b.ctrl_border,
            b.accent,
            b.text_accent,
        );
    }

    let tbadge_rect = DipRect::new(
        row.card_rect.left + 40.0,
        row.card_rect.top + 10.0,
        row.card_rect.left + 102.0,
        row.card_rect.top + 31.0,
    );
    draw_pill(
        rt,
        tbadge_rect,
        row.transport_badge(),
        &formats.small_bold,
        b.accent_soft,
        b.accent,
    );

    let (state_label, state_brush, state_fg) = match vis {
        DeviceCardVisualState::ActiveStreaming => ("ACTIVE", b.success, b.text_accent),
        DeviceCardVisualState::Muted => ("MUTED", b.warning, b.text_accent),
        DeviceCardVisualState::Starting => ("STARTING", b.accent, b.text_accent),
        DeviceCardVisualState::Reconnecting { attempt } => {
            let _ = attempt;
            ("RECONNECTING", b.warning, b.text_accent)
        }
        DeviceCardVisualState::BlockedByFeedbackGuard => ("BLOCKED (SRC)", b.danger, b.text_accent),
        DeviceCardVisualState::HfpQualityWarning => ("HFP MONO", b.warning, b.text_accent),
        DeviceCardVisualState::DeviceError { .. } => ("ERROR", b.danger, b.text_accent),
        DeviceCardVisualState::OfflineSaved => ("OFFLINE", b.ctrl, b.text_dim),
        DeviceCardVisualState::Inactive => ("OFF", b.ctrl, b.text_dim),
    };
    let sbadge_rect = DipRect::new(
        row.card_rect.right - 122.0,
        row.card_rect.top + 10.0,
        row.card_rect.right - 12.0,
        row.card_rect.top + 31.0,
    );
    draw_pill(
        rt,
        sbadge_rect,
        state_label,
        &formats.small_bold,
        state_brush,
        state_fg,
    );

    let fmt_str = if row.sample_rate_hz > 0 {
        format!(
            "{:.1}k {}ch",
            (row.sample_rate_hz as f32) / 1000.0,
            row.channels
        )
    } else {
        String::new()
    };
    draw_text(
        rt,
        &fmt_str,
        &formats.mono_right,
        d2d_rect(
            row.card_rect.right - 204.0,
            row.card_rect.top + 10.0,
            row.card_rect.right - 128.0,
            row.card_rect.top + 31.0,
        ),
        b.text_dim,
    );

    let title_text = if row.is_default_render {
        format!("{} (Default)", row.friendly_name)
    } else {
        row.friendly_name.clone()
    };
    draw_text(
        rt,
        &title_text,
        &formats.body_bold,
        d2d_rect(
            row.card_rect.left + 110.0,
            row.card_rect.top + 9.0,
            row.card_rect.right - 208.0,
            row.card_rect.top + 32.0,
        ),
        if row.blocked_by_feedback_guard {
            b.text_dim
        } else {
            b.text
        },
    );

    // Row 2: Volume slider + Mute + Delay
    let row2_y = row.card_rect.top + 42.0;
    draw_text(
        rt,
        "Vol",
        &formats.small,
        d2d_rect(
            row.card_rect.left + 12.0,
            row2_y,
            row.card_rect.left + 42.0,
            row2_y + 22.0,
        ),
        b.text_dim,
    );

    if let Some(vol_ctrl) = state.control_by_id(ControlId::DeviceVolume(idx)) {
        let norm = (row.volume_percent as f32 / 200.0).clamp(0.0, 1.0);
        let rt_ref: &windows::Win32::Graphics::Direct2D::ID2D1RenderTarget = rt;
        let grad_fill = if !is_hc && vol_ctrl.enabled {
            let accent_stops = accent_gradient_stops(palette);
            create_linear_gradient_brush(
                rt_ref,
                D2D_POINT_2F {
                    x: vol_ctrl.rect.left,
                    y: vol_ctrl.rect.top,
                },
                D2D_POINT_2F {
                    x: vol_ctrl.rect.right,
                    y: vol_ctrl.rect.top,
                },
                &accent_stops,
            )
            .ok()
        } else {
            None
        };
        let fill_brush: &ID2D1Brush = match &grad_fill {
            Some(gb) => gb,
            None => b.accent,
        };
        draw_slider(
            rt,
            vol_ctrl.rect,
            norm,
            Some(0.5), // 100% unity marker
            vol_ctrl.enabled,
            b.meter_track,
            fill_brush,
            b.ctrl_border,
            b.text,
        );
        draw_text(
            rt,
            &format!("{}%", row.volume_percent),
            &formats.mono_small,
            d2d_rect(
                vol_ctrl.rect.right + 6.0,
                row2_y,
                vol_ctrl.rect.right + 46.0,
                row2_y + 22.0,
            ),
            b.text,
        );
    }

    if let Some(mute_ctrl) = state.control_by_id(ControlId::DeviceMute(idx)) {
        let bg = if row.muted {
            b.warning
        } else if state.hovered == Some(mute_ctrl.id) {
            b.ctrl_hover
        } else {
            b.ctrl
        };
        let fg = if row.muted { b.text_accent } else { b.text };
        draw_button(
            rt,
            mute_ctrl.rect,
            if row.muted { "Muted" } else { "Mute" },
            &formats.small_bold,
            bg,
            b.ctrl_border,
            fg,
        );

        draw_text(
            rt,
            "Delay",
            &formats.small,
            d2d_rect(
                mute_ctrl.rect.right + 10.0,
                row2_y,
                mute_ctrl.rect.right + 50.0,
                row2_y + 22.0,
            ),
            b.text_dim,
        );
    }

    if let Some(minus_ctrl) = state.control_by_id(ControlId::DeviceDelayMinus(idx)) {
        let bg = if state.hovered == Some(minus_ctrl.id) {
            b.ctrl_hover
        } else {
            b.ctrl
        };
        draw_button(
            rt,
            minus_ctrl.rect,
            "-",
            &formats.small_bold,
            bg,
            b.ctrl_border,
            b.text,
        );
    }

    if let Some(delay_ctrl) = state.control_by_id(ControlId::DeviceDelayBar(idx)) {
        let norm = (row.delay_ms as f32 / 500.0).clamp(0.0, 1.0);
        let track_rr = D2D1_ROUNDED_RECT {
            rect: to_d2d_rect(delay_ctrl.rect),
            radiusX: 4.0,
            radiusY: 4.0,
        };
        rt.FillRoundedRectangle(&track_rr, b.meter_track);
        if norm > 0.001 {
            let fill_w = delay_ctrl.rect.width() * norm;
            let fill_rr = D2D1_ROUNDED_RECT {
                rect: d2d_rect(
                    delay_ctrl.rect.left,
                    delay_ctrl.rect.top,
                    delay_ctrl.rect.left + fill_w,
                    delay_ctrl.rect.bottom,
                ),
                radiusX: 4.0,
                radiusY: 4.0,
            };
            rt.FillRoundedRectangle(&fill_rr, b.accent_soft);
        }
        rt.DrawRoundedRectangle(&track_rr, b.ctrl_border, 1.0, None);
        draw_text(
            rt,
            &format!("{} ms", row.delay_ms),
            &formats.mono_center,
            to_d2d_rect(delay_ctrl.rect),
            b.text,
        );
    }

    if let Some(plus_ctrl) = state.control_by_id(ControlId::DeviceDelayPlus(idx)) {
        let bg = if state.hovered == Some(plus_ctrl.id) {
            b.ctrl_hover
        } else {
            b.ctrl
        };
        draw_button(
            rt,
            plus_ctrl.rect,
            "+",
            &formats.small_bold,
            bg,
            b.ctrl_border,
            b.text,
        );
    }

    // Row 3: Live Level Meter + dB + drift ppm + notice
    let row3_y = row.card_rect.top + 74.0;
    if row.blocked_by_feedback_guard {
        draw_text(
            rt,
            "Blocked by Self-Routing Feedback Guard (cannot route legacy loopback back into default capture source)",
            &formats.small,
            d2d_rect(
                row.card_rect.left + 12.0,
                row3_y,
                row.card_rect.right - 12.0,
                row3_y + 20.0,
            ),
            b.danger,
        );
        return;
    }

    draw_text(
        rt,
        "Lvl",
        &formats.small,
        d2d_rect(
            row.card_rect.left + 12.0,
            row3_y,
            row.card_rect.left + 42.0,
            row3_y + 18.0,
        ),
        b.text_dim,
    );

    let meter_left = row.card_rect.left + 44.0;
    let meter_right = (row.card_rect.right - 178.0).max(meter_left + 100.0);
    let meter_rect = d2d_rect(meter_left, row3_y + 4.0, meter_right, row3_y + 14.0);
    let meter_rr = D2D1_ROUNDED_RECT {
        rect: meter_rect,
        radiusX: 3.0,
        radiusY: 3.0,
    };
    rt.FillRoundedRectangle(&meter_rr, b.meter_track);

    let rms_norm = db_to_norm(row.rms_db_x10);
    let peak_norm = db_to_norm(row.peak_db_x10);
    let meter_w = meter_right - meter_left;

    if rms_norm > 0.005 {
        let active_w = meter_w * rms_norm;
        if is_hc {
            rt.FillRectangle(
                &d2d_rect(
                    meter_left,
                    meter_rect.top,
                    meter_left + active_w,
                    meter_rect.bottom,
                ),
                b.meter_low,
            );
        } else {
            let rt_ref: &windows::Win32::Graphics::Direct2D::ID2D1RenderTarget = rt;
            let meter_stops = meter_gradient_stops(palette);
            if let Ok(meter_grad) = create_linear_gradient_brush(
                rt_ref,
                D2D_POINT_2F {
                    x: meter_left,
                    y: meter_rect.top,
                },
                D2D_POINT_2F {
                    x: meter_right,
                    y: meter_rect.top,
                },
                &meter_stops,
            ) {
                rt.FillRectangle(
                    &d2d_rect(
                        meter_left,
                        meter_rect.top,
                        meter_left + active_w,
                        meter_rect.bottom,
                    ),
                    &meter_grad,
                );
            } else {
                rt.FillRectangle(
                    &d2d_rect(
                        meter_left,
                        meter_rect.top,
                        meter_left + active_w,
                        meter_rect.bottom,
                    ),
                    b.meter_mid,
                );
            }
        }
    }

    if peak_norm > 0.01 {
        let px = meter_left + meter_w * peak_norm;
        rt.FillRectangle(
            &d2d_rect(
                px - 1.0,
                meter_rect.top - 1.0,
                px + 1.0,
                meter_rect.bottom + 1.0,
            ),
            b.text,
        );
    }

    let db_str = format_db(row.rms_db_x10);
    draw_text(
        rt,
        &db_str,
        &formats.mono_right,
        d2d_rect(meter_right + 6.0, row3_y, meter_right + 64.0, row3_y + 18.0),
        b.text_dim,
    );

    let ppm = (row.drift_ppm_x10 as f32) * 0.1;
    let telem_str = if row.telemetry_slot.is_some() {
        format!("{ppm:+.0} ppm · {}%", row.buffer_fill_pct)
    } else {
        "idle".to_string()
    };
    draw_text(
        rt,
        &telem_str,
        &formats.mono_right,
        d2d_rect(
            meter_right + 68.0,
            row3_y,
            row.card_rect.right - 12.0,
            row3_y + 18.0,
        ),
        b.text_dim,
    );
}

unsafe fn draw_button(
    rt: &ID2D1HwndRenderTarget,
    rect: DipRect,
    label: &str,
    fmt: &IDWriteTextFormat,
    bg: &ID2D1SolidColorBrush,
    border: &ID2D1SolidColorBrush,
    fg: &ID2D1SolidColorBrush,
) {
    let rr = D2D1_ROUNDED_RECT {
        rect: to_d2d_rect(rect),
        radiusX: 5.0,
        radiusY: 5.0,
    };
    rt.FillRoundedRectangle(&rr, bg);
    rt.DrawRoundedRectangle(&rr, border, 1.0, None);
    draw_text(rt, label, fmt, to_d2d_rect(rect), fg);
}

unsafe fn draw_pill(
    rt: &ID2D1HwndRenderTarget,
    rect: DipRect,
    label: &str,
    fmt: &IDWriteTextFormat,
    bg: &ID2D1SolidColorBrush,
    fg: &ID2D1SolidColorBrush,
) {
    let rr = D2D1_ROUNDED_RECT {
        rect: to_d2d_rect(rect),
        radiusX: 4.0,
        radiusY: 4.0,
    };
    rt.FillRoundedRectangle(&rr, bg);
    draw_text_centered(rt, label, fmt, to_d2d_rect(rect), fg);
}

#[allow(clippy::too_many_arguments)]
unsafe fn draw_checkbox(
    rt: &ID2D1HwndRenderTarget,
    ctrl: &ControlNode,
    fmt: &IDWriteTextFormat,
    bg: &ID2D1SolidColorBrush,
    border: &ID2D1SolidColorBrush,
    accent: &ID2D1SolidColorBrush,
    fg: &ID2D1SolidColorBrush,
    check_fg: &ID2D1SolidColorBrush,
) {
    let box_rect = DipRect::new(
        ctrl.rect.left,
        ctrl.rect.top + 2.0,
        ctrl.rect.left + 18.0,
        ctrl.rect.top + 20.0,
    );
    draw_checkbox_box(
        rt,
        box_rect,
        ctrl.checked,
        ctrl.enabled,
        bg,
        border,
        accent,
        check_fg,
    );
    draw_text(
        rt,
        &ctrl.name,
        fmt,
        d2d_rect(
            ctrl.rect.left + 26.0,
            ctrl.rect.top,
            ctrl.rect.right,
            ctrl.rect.bottom,
        ),
        fg,
    );
}

#[allow(clippy::too_many_arguments)]
unsafe fn draw_checkbox_box(
    rt: &ID2D1HwndRenderTarget,
    rect: DipRect,
    checked: bool,
    enabled: bool,
    bg: &ID2D1SolidColorBrush,
    border: &ID2D1SolidColorBrush,
    accent: &ID2D1SolidColorBrush,
    check_fg: &ID2D1SolidColorBrush,
) {
    let rr = D2D1_ROUNDED_RECT {
        rect: to_d2d_rect(rect),
        radiusX: 3.5,
        radiusY: 3.5,
    };
    rt.FillRoundedRectangle(&rr, if checked && enabled { accent } else { bg });
    rt.DrawRoundedRectangle(
        &rr,
        if checked && enabled { accent } else { border },
        1.2,
        None,
    );
    if checked {
        let p1 = D2D_POINT_2F {
            x: rect.left + rect.width() * 0.24,
            y: rect.top + rect.height() * 0.52,
        };
        let p2 = D2D_POINT_2F {
            x: rect.left + rect.width() * 0.44,
            y: rect.top + rect.height() * 0.72,
        };
        let p3 = D2D_POINT_2F {
            x: rect.left + rect.width() * 0.78,
            y: rect.top + rect.height() * 0.30,
        };
        rt.DrawLine(p1, p2, check_fg, 2.0, None);
        rt.DrawLine(p2, p3, check_fg, 2.0, None);
    }
}

#[allow(clippy::too_many_arguments)]
unsafe fn draw_slider(
    rt: &ID2D1HwndRenderTarget,
    rect: DipRect,
    norm: f32,
    unity_mark: Option<f32>,
    enabled: bool,
    track: &ID2D1SolidColorBrush,
    accent: &ID2D1Brush,
    border: &ID2D1SolidColorBrush,
    thumb: &ID2D1SolidColorBrush,
) {
    let cy = (rect.top + rect.bottom) * 0.5;
    let track_rect = d2d_rect(rect.left + 6.0, cy - 3.0, rect.right - 6.0, cy + 3.0);
    let track_w = (track_rect.right - track_rect.left).max(1.0);
    let rr = D2D1_ROUNDED_RECT {
        rect: track_rect,
        radiusX: 3.0,
        radiusY: 3.0,
    };
    rt.FillRoundedRectangle(&rr, track);

    if let Some(mark) = unity_mark {
        let mx = track_rect.left + track_w * mark;
        rt.FillRectangle(&d2d_rect(mx - 0.5, cy - 6.0, mx + 0.5, cy + 6.0), border);
    }

    let knob_x = track_rect.left + track_w * norm.clamp(0.0, 1.0);
    let fill_rr = D2D1_ROUNDED_RECT {
        rect: d2d_rect(track_rect.left, track_rect.top, knob_x, track_rect.bottom),
        radiusX: 3.0,
        radiusY: 3.0,
    };
    rt.FillRoundedRectangle(&fill_rr, if enabled { accent } else { border });

    rt.FillEllipse(
        &D2D1_ELLIPSE {
            point: D2D_POINT_2F { x: knob_x, y: cy },
            radiusX: 6.5,
            radiusY: 6.5,
        },
        if enabled { thumb } else { border },
    );
}

unsafe fn draw_focus_ring(rt: &ID2D1HwndRenderTarget, rect: DipRect, brush: &ID2D1SolidColorBrush) {
    let rr = D2D1_ROUNDED_RECT {
        rect: d2d_rect(
            rect.left - 2.0,
            rect.top - 2.0,
            rect.right + 2.0,
            rect.bottom + 2.0,
        ),
        radiusX: 5.0,
        radiusY: 5.0,
    };
    rt.DrawRoundedRectangle(&rr, brush, 2.0, None);
}

unsafe fn draw_text(
    rt: &ID2D1HwndRenderTarget,
    text: &str,
    fmt: &IDWriteTextFormat,
    rect: D2D_RECT_F,
    brush: &ID2D1SolidColorBrush,
) {
    let wide: Vec<u16> = text.encode_utf16().collect();
    rt.DrawText(
        &wide,
        fmt,
        &rect,
        brush,
        D2D1_DRAW_TEXT_OPTIONS_CLIP,
        DWRITE_MEASURING_MODE_NATURAL,
    );
}

unsafe fn draw_text_centered(
    rt: &ID2D1HwndRenderTarget,
    text: &str,
    fmt: &IDWriteTextFormat,
    rect: D2D_RECT_F,
    brush: &ID2D1SolidColorBrush,
) {
    draw_text(rt, text, fmt, rect, brush);
}

fn db_to_norm(db_x10: i16) -> f32 {
    if db_x10 <= -600 {
        0.0
    } else if db_x10 >= 0 {
        1.0
    } else {
        ((db_x10 + 600) as f32) / 600.0
    }
}

fn format_db(db_x10: i16) -> String {
    if db_x10 <= MIN_DB_X10 {
        "-inf dB".to_string()
    } else {
        format!("{:.1} dB", (db_x10 as f32) * 0.1)
    }
}

/// Computes `(status_text_rect, right_slot_rect)` in DIPs for the capture status strip
/// (`52..88` DIP), preserving an 8 DIP gutter before Master Peak (or 12 DIP before the Retry
/// Capture button when `is_capture_err` is true).
pub const fn status_strip_rects(width: f32, is_capture_err: bool) -> (DipRect, DipRect) {
    if is_capture_err {
        (
            DipRect::new(34.0, 55.0, width - 146.0, 84.0),
            DipRect::new(width - 134.0, 56.0, width - 16.0, 82.0),
        )
    } else {
        (
            DipRect::new(34.0, 55.0, width - 168.0, 84.0),
            DipRect::new(width - 160.0, 56.0, width - 16.0, 82.0),
        )
    }
}

/// Computes `(devices_header_rect, status_notice_rect)` in DIPs for the output devices section
/// header (`126..154` DIP), preserving an 8 DIP gutter between them.
pub const fn devices_header_rects(width: f32) -> (DipRect, DipRect) {
    (
        DipRect::new(16.0, 130.0, width - 220.0, 150.0),
        DipRect::new(width - 212.0, 130.0, width - 16.0, 150.0),
    )
}

#[inline]
const fn d2d_rect(left: f32, top: f32, right: f32, bottom: f32) -> D2D_RECT_F {
    D2D_RECT_F {
        left,
        top,
        right,
        bottom,
    }
}

#[inline]
const fn to_d2d_rect(r: DipRect) -> D2D_RECT_F {
    D2D_RECT_F {
        left: r.left,
        top: r.top,
        right: r.right,
        bottom: r.bottom,
    }
}

fn is_device_control(id: ControlId) -> bool {
    matches!(
        id,
        ControlId::DeviceEnable(_)
            | ControlId::DeviceVolume(_)
            | ControlId::DeviceMute(_)
            | ControlId::DeviceDelayMinus(_)
            | ControlId::DeviceDelayBar(_)
            | ControlId::DeviceDelayPlus(_)
            | ControlId::DeviceRemoveOffline(_)
    )
}

unsafe fn create_text_formats(factory: &IDWriteFactory) -> windows::core::Result<TextFormats> {
    let make_font =
        |family, size: f32, weight, halign| -> windows::core::Result<IDWriteTextFormat> {
            let fmt = factory.CreateTextFormat(
                family,
                None,
                weight,
                DWRITE_FONT_STYLE_NORMAL,
                DWRITE_FONT_STRETCH_NORMAL,
                size,
                w!("en-US"),
            )?;
            fmt.SetTextAlignment(halign)?;
            fmt.SetParagraphAlignment(DWRITE_PARAGRAPH_ALIGNMENT_CENTER)?;
            fmt.SetWordWrapping(DWRITE_WORD_WRAPPING_NO_WRAP)?;
            let trimming = DWRITE_TRIMMING {
                granularity: DWRITE_TRIMMING_GRANULARITY_CHARACTER,
                delimiter: 0,
                delimiterCount: 0,
            };
            let _ = fmt.SetTrimming(&trimming, None);
            Ok(fmt)
        };
    let make = |size: f32, weight, halign| make_font(w!("Segoe UI"), size, weight, halign);

    Ok(TextFormats {
        title: make(16.0, DWRITE_FONT_WEIGHT_BOLD, DWRITE_TEXT_ALIGNMENT_LEADING)?,
        body_bold: make(
            13.0,
            DWRITE_FONT_WEIGHT_SEMI_BOLD,
            DWRITE_TEXT_ALIGNMENT_LEADING,
        )?,
        small: make(
            11.5,
            DWRITE_FONT_WEIGHT_NORMAL,
            DWRITE_TEXT_ALIGNMENT_LEADING,
        )?,
        small_bold: make(
            11.5,
            DWRITE_FONT_WEIGHT_SEMI_BOLD,
            DWRITE_TEXT_ALIGNMENT_CENTER,
        )?,
        small_bold_left: make(
            11.5,
            DWRITE_FONT_WEIGHT_SEMI_BOLD,
            DWRITE_TEXT_ALIGNMENT_LEADING,
        )?,
        center: make(
            12.0,
            DWRITE_FONT_WEIGHT_NORMAL,
            DWRITE_TEXT_ALIGNMENT_CENTER,
        )?,
        right_small: make(
            11.5,
            DWRITE_FONT_WEIGHT_NORMAL,
            DWRITE_TEXT_ALIGNMENT_TRAILING,
        )?,
        mono_small: make_font(
            w!("Consolas"),
            11.0,
            DWRITE_FONT_WEIGHT_SEMI_BOLD,
            DWRITE_TEXT_ALIGNMENT_LEADING,
        )?,
        mono_center: make_font(
            w!("Consolas"),
            11.5,
            DWRITE_FONT_WEIGHT_NORMAL,
            DWRITE_TEXT_ALIGNMENT_CENTER,
        )?,
        mono_right: make_font(
            w!("Consolas"),
            11.0,
            DWRITE_FONT_WEIGHT_NORMAL,
            DWRITE_TEXT_ALIGNMENT_TRAILING,
        )?,
    })
}

#[inline]
const fn color_rgb_hex(hex: u32) -> D2D1_COLOR_F {
    D2D1_COLOR_F {
        r: (((hex >> 16) & 0xFF) as f32) / 255.0,
        g: (((hex >> 8) & 0xFF) as f32) / 255.0,
        b: ((hex & 0xFF) as f32) / 255.0,
        a: 1.0,
    }
}

#[inline]
fn accent_gradient_stops(p: &ThemePalette) -> [D2D1_GRADIENT_STOP; 3] {
    [
        D2D1_GRADIENT_STOP {
            position: 0.0,
            color: p.accent_grad_start,
        },
        D2D1_GRADIENT_STOP {
            position: 0.52,
            color: p.accent_grad_mid,
        },
        D2D1_GRADIENT_STOP {
            position: 1.0,
            color: p.accent_grad_end,
        },
    ]
}

#[inline]
fn meter_gradient_stops(p: &ThemePalette) -> [D2D1_GRADIENT_STOP; 3] {
    [
        D2D1_GRADIENT_STOP {
            position: 0.0,
            color: p.meter_low,
        },
        D2D1_GRADIENT_STOP {
            position: 0.55,
            color: p.meter_mid,
        },
        D2D1_GRADIENT_STOP {
            position: 1.0,
            color: p.meter_high,
        },
    ]
}

#[allow(clippy::too_many_arguments)]
unsafe fn draw_brand_emblem_vector(
    d2d_factory: &ID2D1Factory,
    rt: &ID2D1HwndRenderTarget,
    x: f32,
    y: f32,
    size: f32,
    p: &ThemePalette,
    brush_accent: &ID2D1SolidColorBrush,
    brush_text_accent: &ID2D1SolidColorBrush,
) -> windows::core::Result<()> {
    let s = size / 26.0;
    let is_hc = p.kind == ThemeKind::HighContrast;
    let rt_ref: &windows::Win32::Graphics::Direct2D::ID2D1RenderTarget = rt;

    let squircle = D2D1_ROUNDED_RECT {
        rect: d2d_rect(x, y, x + size, y + size),
        radiusX: 6.5 * s,
        radiusY: 6.5 * s,
    };

    if is_hc {
        rt.FillRoundedRectangle(&squircle, brush_accent);
    } else {
        let squircle_stops = [
            D2D1_GRADIENT_STOP {
                position: 0.0,
                color: color_rgb_hex(0x1C1815),
            },
            D2D1_GRADIENT_STOP {
                position: 1.0,
                color: color_rgb_hex(0x0E0D0C),
            },
        ];
        let squircle_grad = create_linear_gradient_brush(
            rt_ref,
            D2D_POINT_2F { x, y },
            D2D_POINT_2F { x, y: y + size },
            &squircle_stops,
        )?;
        let bevel_border = create_solid_color_brush(rt_ref, &color_rgb_hex(0x332B25))?;
        rt.FillRoundedRectangle(&squircle, &squircle_grad);
        rt.DrawRoundedRectangle(&squircle, &bevel_border, 1.0 * s, None);
    }

    let accent_grad_holder;
    let fg_brush: &ID2D1Brush = if is_hc {
        brush_text_accent
    } else {
        let accent_stops = accent_gradient_stops(p);
        accent_grad_holder = create_linear_gradient_brush(
            rt_ref,
            D2D_POINT_2F { x, y: y + size },
            D2D_POINT_2F { x: x + size, y },
            &accent_stops,
        )?;
        &accent_grad_holder
    };

    let pt = |u: f32, v: f32| D2D_POINT_2F {
        x: x + (u / 512.0) * size,
        y: y + (v / 512.0) * size,
    };

    let fan_geom = d2d_factory.CreatePathGeometry()?;
    {
        let sink = fan_geom.Open()?;
        let start = pt(148.0, 256.0);

        sink.BeginFigure(start, D2D1_FIGURE_BEGIN_HOLLOW);
        sink.AddBezier(&D2D1_BEZIER_SEGMENT {
            point1: pt(220.0, 256.0),
            point2: pt(232.0, 148.0),
            point3: pt(316.0, 148.0),
        });
        sink.EndFigure(D2D1_FIGURE_END_OPEN);

        sink.BeginFigure(start, D2D1_FIGURE_BEGIN_HOLLOW);
        sink.AddLine(pt(326.0, 256.0));
        sink.EndFigure(D2D1_FIGURE_END_OPEN);

        sink.BeginFigure(start, D2D1_FIGURE_BEGIN_HOLLOW);
        sink.AddBezier(&D2D1_BEZIER_SEGMENT {
            point1: pt(220.0, 256.0),
            point2: pt(232.0, 364.0),
            point3: pt(316.0, 364.0),
        });
        sink.EndFigure(D2D1_FIGURE_END_OPEN);
        sink.Close()?;
    }

    let arc_geom = d2d_factory.CreatePathGeometry()?;
    {
        let sink = arc_geom.Open()?;
        let arc_r = (106.0 / 512.0) * size;
        sink.BeginFigure(pt(402.0, 184.0), D2D1_FIGURE_BEGIN_HOLLOW);
        sink.AddArc(&D2D1_ARC_SEGMENT {
            point: pt(402.0, 328.0),
            size: D2D_SIZE_F {
                width: arc_r,
                height: arc_r,
            },
            rotationAngle: 0.0,
            sweepDirection: D2D1_SWEEP_DIRECTION_CLOCKWISE,
            arcSize: D2D1_ARC_SIZE_SMALL,
        });
        sink.EndFigure(D2D1_FIGURE_END_OPEN);
        sink.Close()?;
    }

    let round_stroke = d2d_factory
        .CreateStrokeStyle(
            &D2D1_STROKE_STYLE_PROPERTIES {
                startCap: D2D1_CAP_STYLE_ROUND,
                endCap: D2D1_CAP_STYLE_ROUND,
                dashCap: D2D1_CAP_STYLE_ROUND,
                ..Default::default()
            },
            None,
        )
        .ok();

    rt.DrawGeometry(&fan_geom, fg_brush, 1.3 * s, round_stroke.as_ref());
    rt.DrawGeometry(&arc_geom, fg_brush, 1.05 * s, round_stroke.as_ref());

    let src = pt(136.0, 256.0);
    let out_top = pt(344.0, 148.0);
    let out_mid = pt(356.0, 256.0);
    let out_bot = pt(344.0, 364.0);

    let nodes = [
        (src, 2.25 * s, 0.90 * s),
        (out_top, 1.55 * s, 0.58 * s),
        (out_mid, 1.75 * s, 0.68 * s),
        (out_bot, 1.55 * s, 0.58 * s),
    ];

    for (center, outer_r, _) in nodes {
        rt.FillEllipse(
            &D2D1_ELLIPSE {
                point: center,
                radiusX: outer_r,
                radiusY: outer_r,
            },
            fg_brush,
        );
    }

    if !is_hc {
        let inner_dot_brush = create_solid_color_brush(rt_ref, &color_rgb_hex(0x14110F))?;
        for (center, _, inner_r) in nodes {
            rt.FillEllipse(
                &D2D1_ELLIPSE {
                    point: center,
                    radiusX: inner_r,
                    radiusY: inner_r,
                },
                &inner_dot_brush,
            );
        }
    }

    Ok(())
}

unsafe fn create_linear_gradient_brush(
    rt: &windows::Win32::Graphics::Direct2D::ID2D1RenderTarget,
    start: D2D_POINT_2F,
    end: D2D_POINT_2F,
    stops: &[D2D1_GRADIENT_STOP],
) -> windows::core::Result<ID2D1LinearGradientBrush> {
    let collection: ID2D1GradientStopCollection =
        rt.CreateGradientStopCollection(stops, D2D1_GAMMA_2_2, D2D1_EXTEND_MODE_CLAMP)?;
    let props = D2D1_LINEAR_GRADIENT_BRUSH_PROPERTIES {
        startPoint: start,
        endPoint: end,
    };
    type CreateLinearGradientBrushFn = unsafe extern "system" fn(
        *mut core::ffi::c_void,
        *const D2D1_LINEAR_GRADIENT_BRUSH_PROPERTIES,
        *const core::ffi::c_void,
        *mut core::ffi::c_void,
        *mut *mut core::ffi::c_void,
    ) -> HRESULT;
    let vtable = Interface::vtable(rt) as *const _ as *const usize;
    let f: CreateLinearGradientBrushFn = core::mem::transmute(*vtable.add(10));
    let mut out = core::ptr::null_mut();
    f(
        rt.as_raw(),
        &props,
        core::ptr::null(),
        collection.as_raw(),
        &mut out,
    )
    .ok()?;
    windows::core::Type::from_abi(out)
}

/// Invokes `ID2D1RenderTarget::CreateSolidColorBrush` via its fixed COM vtable slot (index 8)
/// because `windows::Win32::Graphics::Direct2D` gates the wrapper behind `Foundation_Numerics`.
unsafe fn create_solid_color_brush(
    rt: &windows::Win32::Graphics::Direct2D::ID2D1RenderTarget,
    color: &D2D1_COLOR_F,
) -> windows::core::Result<ID2D1SolidColorBrush> {
    type CreateBrushFn = unsafe extern "system" fn(
        *mut core::ffi::c_void,
        *const D2D1_COLOR_F,
        *const core::ffi::c_void,
        *mut *mut core::ffi::c_void,
    ) -> HRESULT;
    let vtable = Interface::vtable(rt) as *const _ as *const usize;
    let f: CreateBrushFn = core::mem::transmute(*vtable.add(8));
    let mut out = core::ptr::null_mut();
    f(rt.as_raw(), color, core::ptr::null(), &mut out).ok()?;
    windows::core::Type::from_abi(out)
}

/// Suppress unused field warning if color helper is imported cleanly.
#[allow(dead_code)]
fn _color_marker(_: D2D1_COLOR_F) {}
