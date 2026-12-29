use crate::app::startup;
use crate::audio_engine::{self, EngineController};
use crate::core::config::{load_config, resolve_config_path, save_config_atomic};
use crate::core::types::{
    AppConfig, EngineCommand, EngineEvent, RoutingProfile, MAX_DELAY_MS, MAX_VOLUME_PERCENT,
};
use crate::ui::accessibility::{
    create_root_provider, notify_focus_changed, notify_invoked, notify_range_changed,
    notify_toggle_changed, UiaAction, UiaShared, WM_UIA_ACTION,
};
use crate::ui::controls::{ActiveDrag, ControlId, UiState};
use crate::ui::renderer::D2dRenderer;
use crate::ui::theme::{ThemeKind, ThemePalette};
use crate::ui::tray::{
    load_app_icon_large, load_app_icon_small, TrayAction, TrayManager, TrayMenuModel,
    WM_TRAY_CALLBACK,
};
use crate::ui::{StaComGuard, UiError};
use std::cell::{Cell, RefCell};
use std::path::PathBuf;
use std::rc::Rc;
use windows::core::{w, HSTRING};
use windows::Win32::Foundation::{BOOL, HWND, LPARAM, LRESULT, POINT, RECT, WPARAM};
use windows::Win32::Graphics::Dwm::{DwmSetWindowAttribute, DWMWA_USE_IMMERSIVE_DARK_MODE};
use windows::Win32::Graphics::Gdi::{
    ClientToScreen, CreateFontW, DeleteObject, GetStockObject, InvalidateRect, ValidateRect,
    CLEARTYPE_QUALITY, CLIP_DEFAULT_PRECIS, DEFAULT_CHARSET, DEFAULT_GUI_FONT, DEFAULT_PITCH,
    FW_NORMAL, HBRUSH, OUT_DEFAULT_PRECIS,
};
use windows::Win32::System::LibraryLoader::GetModuleHandleW;
use windows::Win32::UI::Accessibility::{UiaReturnRawElementProvider, UiaRootObjectId};
use windows::Win32::UI::Controls::WM_MOUSELEAVE;
use windows::Win32::UI::HiDpi::{AdjustWindowRectExForDpi, GetDpiForWindow};
use windows::Win32::UI::Input::KeyboardAndMouse::{
    EnableWindow, GetKeyState, ReleaseCapture, SetCapture, SetFocus, TrackMouseEvent, TME_LEAVE,
    TRACKMOUSEEVENT, VK_CONTROL, VK_ESCAPE, VK_LEFT, VK_M, VK_NEXT, VK_PRIOR, VK_RETURN, VK_RIGHT,
    VK_SHIFT, VK_SPACE, VK_TAB,
};
use windows::Win32::UI::WindowsAndMessaging::{
    AppendMenuW, CreatePopupMenu, CreateWindowExW, DefWindowProcW, DestroyMenu, DestroyWindow,
    DispatchMessageW, GetClientRect, GetMessageW, GetWindowLongPtrW, GetWindowRect, GetWindowTextW,
    IsChild, IsDialogMessageW, IsWindow, KillTimer, LoadCursorW, PostQuitMessage, RegisterClassExW,
    RegisterWindowMessageW, SendMessageW, SetForegroundWindow, SetTimer, SetWindowLongPtrW,
    SetWindowPos, ShowWindow, TrackPopupMenu, TranslateMessage, BS_DEFPUSHBUTTON, BS_PUSHBUTTON,
    CS_HREDRAW, CS_VREDRAW, ES_AUTOHSCROLL, GWLP_USERDATA, HMENU, IDC_ARROW, IDOK, MF_CHECKED,
    MF_STRING, MF_UNCHECKED, MINMAXINFO, MSG, SWP_NOACTIVATE, SWP_NOMOVE, SWP_NOZORDER, SW_HIDE,
    SW_RESTORE, SW_SHOW, TPM_LEFTALIGN, TPM_NONOTIFY, TPM_RETURNCMD, TPM_TOPALIGN, WINDOW_EX_STYLE,
    WINDOW_STYLE, WM_CAPTURECHANGED, WM_CHAR, WM_CLOSE, WM_COMMAND, WM_CREATE, WM_DESTROY,
    WM_DPICHANGED, WM_ENDSESSION, WM_GETMINMAXINFO, WM_GETOBJECT, WM_KEYDOWN, WM_LBUTTONDBLCLK,
    WM_LBUTTONDOWN, WM_LBUTTONUP, WM_MOUSEMOVE, WM_MOUSEWHEEL, WM_NCDESTROY, WM_PAINT,
    WM_QUERYENDSESSION, WM_RBUTTONUP, WM_SETFONT, WM_SIZE, WM_SYSCOLORCHANGE, WM_THEMECHANGED,
    WM_TIMER, WNDCLASSEXW, WS_BORDER, WS_CAPTION, WS_CHILD, WS_EX_APPWINDOW, WS_EX_DLGMODALFRAME,
    WS_OVERLAPPEDWINDOW, WS_POPUP, WS_SYSMENU, WS_TABSTOP, WS_VISIBLE,
};

const TELEMETRY_TIMER_ID: usize = 1;
const TELEMETRY_INTERVAL_MS: u32 = 33; // ~30 Hz when visible
const BOOTSTRAP_TIMER_ID: usize = 2;
const BOOTSTRAP_INTERVAL_MS: u32 = 250; // lightweight check only until initial DevicesSnapshot arrives
const BOOTSTRAP_MAX_TICKS: u32 = 40;
const DEFERRED_INIT_TIMER_ID: usize = 3;

struct WindowApp {
    hwnd: HWND,
    cli_minimized: bool,
    initialized: Cell<bool>,
    initializing: Cell<bool>,
    dpi_sized: Cell<bool>,
    engine: RefCell<Option<EngineController>>,
    config_path: RefCell<PathBuf>,
    state: Rc<RefCell<UiState>>,
    uia_shared: Rc<UiaShared>,
    palette: RefCell<Option<ThemePalette>>,
    renderer: RefCell<Option<D2dRenderer>>,
    tray: RefCell<TrayManager>,
    show_window_msg: u32,
    dpi: Cell<u32>,
    visible: Cell<bool>,
    timer_active: Cell<bool>,
    bootstrap_timer_active: Cell<bool>,
    bootstrap_ticks: Cell<u32>,
    received_initial_snapshot: Cell<bool>,
    tracking_mouse_leave: Cell<bool>,
    exiting: Cell<bool>,
    prompt_open: Cell<bool>,
    fatal_error: RefCell<Option<(String, bool)>>,
    com_guard: RefCell<Option<StaComGuard>>,
}

pub fn run_main_window(cli_minimized: bool) -> Result<(), UiError> {
    unsafe {
        let hinstance = GetModuleHandleW(None)
            .map_err(|e| UiError::Win32(format!("GetModuleHandleW failed: {e}")))?;

        let class_name = w!("VelAstra.MultiAudio.MainWindow");
        let app_icon_large = load_app_icon_large();
        let app_icon_small = load_app_icon_small();
        let wc = WNDCLASSEXW {
            cbSize: std::mem::size_of::<WNDCLASSEXW>() as u32,
            style: CS_HREDRAW | CS_VREDRAW,
            lpfnWndProc: Some(main_wnd_proc),
            hInstance: hinstance.into(),
            hIcon: app_icon_large,
            hCursor: LoadCursorW(None, IDC_ARROW).unwrap_or_default(),
            hbrBackground: HBRUSH::default(),
            lpszClassName: class_name,
            hIconSm: app_icon_small,
            ..Default::default()
        };

        if RegisterClassExW(&wc) == 0 {
            return Err(UiError::Win32("RegisterClassExW failed".to_string()));
        }

        let style = WS_OVERLAPPEDWINDOW;
        let ex_style = WS_EX_APPWINDOW;
        let hwnd = CreateWindowExW(
            ex_style,
            class_name,
            w!("Multi-Audio"),
            style,
            120,
            120,
            796,
            649,
            None,
            None,
            hinstance,
            None,
        )
        .map_err(|e| UiError::Win32(format!("CreateWindowExW failed: {e}")))?;

        let initial_dpi = GetDpiForWindow(hwnd).max(96);
        let tray = TrayManager::new_with_icon(hwnd, app_icon_small);
        let show_window_msg = RegisterWindowMessageW(w!("VelAstra.MultiAudio.ShowWindow"));
        let state = Rc::new(RefCell::new(UiState::new(AppConfig::default())));
        let uia_shared = UiaShared::new(hwnd, Rc::clone(&state));

        let app = Rc::new(WindowApp {
            hwnd,
            cli_minimized,
            initialized: Cell::new(false),
            initializing: Cell::new(false),
            dpi_sized: Cell::new(false),
            engine: RefCell::new(None),
            config_path: RefCell::new(PathBuf::new()),
            state,
            uia_shared,
            palette: RefCell::new(None),
            renderer: RefCell::new(None),
            tray: RefCell::new(tray),
            show_window_msg,
            dpi: Cell::new(initial_dpi),
            visible: Cell::new(false),
            timer_active: Cell::new(false),
            bootstrap_timer_active: Cell::new(false),
            bootstrap_ticks: Cell::new(0),
            received_initial_snapshot: Cell::new(false),
            tracking_mouse_leave: Cell::new(false),
            exiting: Cell::new(false),
            prompt_open: Cell::new(false),
            fatal_error: RefCell::new(None),
            com_guard: RefCell::new(None),
        });

        SetWindowLongPtrW(hwnd, GWLP_USERDATA, Rc::into_raw(Rc::clone(&app)) as isize);
        SetTimer(hwnd, DEFERRED_INIT_TIMER_ID, 1, None);

        let mut msg = MSG::default();
        while GetMessageW(&mut msg, None, 0, 0).as_bool() {
            let _ = TranslateMessage(&msg);
            DispatchMessageW(&msg);
        }

        // Keep `app` alive across the entire message loop; release any leftover GWLP_USERDATA ref if WM_NCDESTROY didn't run.
        let leftover = GetWindowLongPtrW(hwnd, GWLP_USERDATA) as *const WindowApp;
        if !leftover.is_null() {
            SetWindowLongPtrW(hwnd, GWLP_USERDATA, 0);
            let _ = Rc::from_raw(leftover);
        }

        if let Some((message, start_minimized)) = app.fatal_error.borrow_mut().take() {
            return Err(UiError::EngineInit {
                message,
                start_minimized,
            });
        }

        Ok(())
    }
}

impl WindowApp {
    fn ensure_com_sta(&self) -> Result<(), UiError> {
        if self.com_guard.borrow().is_some() {
            return Ok(());
        }
        let guard = StaComGuard::acquire()?;
        *self.com_guard.borrow_mut() = Some(guard);
        Ok(())
    }

    fn ensure_initialized(&self) -> bool {
        if self.initialized.get() {
            return true;
        }
        if self.initializing.get() || self.exiting.get() {
            return false;
        }
        self.initializing.set(true);
        unsafe {
            let _ = KillTimer(self.hwnd, DEFERRED_INIT_TIMER_ID);
        }

        if let Err(err) = self.ensure_com_sta() {
            *self.fatal_error.borrow_mut() = Some((err.to_string(), self.cli_minimized));
            self.initializing.set(false);
            self.request_exit();
            return false;
        }

        let exe_dir = startup::current_exe_path()
            .ok()
            .and_then(|p| p.parent().map(|d| d.to_path_buf()))
            .unwrap_or_else(|| PathBuf::from("."));
        let appdata_dir = std::env::var_os("APPDATA")
            .map(PathBuf::from)
            .unwrap_or_else(|| exe_dir.clone());
        let config_path = resolve_config_path(&exe_dir, &appdata_dir);
        let mut config = load_config(&config_path);
        config.app_settings.start_with_windows = startup::is_start_with_windows_enabled();
        let start_minimized = self.cli_minimized || config.app_settings.start_minimized;

        if self.palette.borrow().is_none() {
            let detected = ThemePalette::detect();
            apply_titlebar_theme(self.hwnd, &detected);
            *self.palette.borrow_mut() = Some(detected);
        }

        let engine = match audio_engine::start_engine(&config) {
            Ok(ctrl) => ctrl,
            Err(err) => {
                let msg = format!("Failed to initialize Multi-Audio engine: {err:?}");
                *self.fatal_error.borrow_mut() = Some((msg, start_minimized));
                self.initializing.set(false);
                self.request_exit();
                return false;
            }
        };

        *self.config_path.borrow_mut() = config_path;
        *self.engine.borrow_mut() = Some(engine);
        {
            let mut st = self.state.borrow_mut();
            st.config = config;
            st.rebuild_rows();
            st.relayout();
        }
        self.initialized.set(true);
        self.initializing.set(false);

        self.drain_engine_events_inner(false);
        let (master_muted, active_sinks) = {
            let st = self.state.borrow();
            (st.config.master_muted, st.active_streaming_count())
        };
        if master_muted || active_sinks > 0 {
            self.update_tray_tooltip();
        }
        if !self.received_initial_snapshot.get() {
            self.start_bootstrap_timer();
        }

        true
    }

    fn apply_initial_dpi_sizing(&self) {
        if self.dpi_sized.get() {
            return;
        }
        self.dpi_sized.set(true);
        unsafe {
            let dpi = GetDpiForWindow(self.hwnd).max(96);
            self.dpi.set(dpi);
            let scale = (dpi as f32) / 96.0;
            let mut client_rect = RECT {
                left: 0,
                top: 0,
                right: (780.0 * scale).round() as i32,
                bottom: (610.0 * scale).round() as i32,
            };
            let _ = AdjustWindowRectExForDpi(
                &mut client_rect,
                WS_OVERLAPPEDWINDOW,
                false,
                WS_EX_APPWINDOW,
                dpi,
            );
            let _ = SetWindowPos(
                self.hwnd,
                None,
                0,
                0,
                client_rect.right - client_rect.left,
                client_rect.bottom - client_rect.top,
                SWP_NOZORDER | SWP_NOACTIVATE | SWP_NOMOVE,
            );
        }
        self.sync_viewport_size();
    }
    fn sync_viewport_size(&self) {
        let mut rc = RECT::default();
        unsafe {
            let _ = GetClientRect(self.hwnd, &mut rc);
        }
        let w_px = (rc.right - rc.left).max(1) as u32;
        let h_px = (rc.bottom - rc.top).max(1) as u32;
        let scale = (self.dpi.get().max(96) as f32) / 96.0;
        if let Some(renderer) = self.renderer.borrow_mut().as_mut() {
            renderer.resize(w_px, h_px);
        }
        let mut state = self.state.borrow_mut();
        state.viewport_w_dip = (w_px as f32) / scale;
        state.viewport_h_dip = (h_px as f32) / scale;
        state.relayout();
    }

    fn start_bootstrap_timer(&self) {
        if !self.bootstrap_timer_active.get() && !self.exiting.get() {
            unsafe {
                SetTimer(self.hwnd, BOOTSTRAP_TIMER_ID, BOOTSTRAP_INTERVAL_MS, None);
            }
            self.bootstrap_timer_active.set(true);
        }
    }

    fn stop_bootstrap_timer(&self) {
        if self.bootstrap_timer_active.get() {
            unsafe {
                let _ = KillTimer(self.hwnd, BOOTSTRAP_TIMER_ID);
            }
            self.bootstrap_timer_active.set(false);
        }
    }

    fn show_window(&self) {
        if self.exiting.get() {
            return;
        }
        if !self.ensure_initialized() {
            return;
        }
        self.apply_initial_dpi_sizing();
        self.stop_bootstrap_timer();
        self.drain_engine_events();
        if let Some(engine) = self.engine.borrow().as_ref() {
            self.state
                .borrow_mut()
                .sync_from_telemetry(engine.telemetry());
        }
        self.visible.set(true);
        unsafe {
            let _ = ShowWindow(self.hwnd, SW_RESTORE);
            let _ = ShowWindow(self.hwnd, SW_SHOW);
            let _ = SetForegroundWindow(self.hwnd);
            if !self.timer_active.get() {
                SetTimer(self.hwnd, TELEMETRY_TIMER_ID, TELEMETRY_INTERVAL_MS, None);
                self.timer_active.set(true);
            }
            let _ = InvalidateRect(self.hwnd, None, false);
        }
    }

    fn hide_to_tray(&self) {
        self.visible.set(false);
        unsafe {
            if self.timer_active.get() {
                let _ = KillTimer(self.hwnd, TELEMETRY_TIMER_ID);
                self.timer_active.set(false);
            }
            let _ = ShowWindow(self.hwnd, SW_HIDE);
        }
        if !self.received_initial_snapshot.get() && !self.exiting.get() {
            self.start_bootstrap_timer();
        }
        self.persist_config();
    }

    fn request_exit(&self) {
        self.exiting.set(true);
        unsafe {
            if self.timer_active.get() {
                let _ = KillTimer(self.hwnd, TELEMETRY_TIMER_ID);
                self.timer_active.set(false);
            }
            self.stop_bootstrap_timer();
            let _ = DestroyWindow(self.hwnd);
        }
    }

    fn cleanup_on_destroy(&self) {
        self.exiting.set(true);
        unsafe {
            let _ = KillTimer(self.hwnd, DEFERRED_INIT_TIMER_ID);
        }
        if self.timer_active.get() {
            unsafe {
                let _ = KillTimer(self.hwnd, TELEMETRY_TIMER_ID);
            }
            self.timer_active.set(false);
        }
        self.stop_bootstrap_timer();
        self.tray.borrow_mut().remove();
        self.persist_config();
        *self.renderer.borrow_mut() = None;
        let engine = self.engine.borrow_mut().take();
        if let Some(engine) = engine {
            engine.shutdown();
        }
    }

    fn paint_window(&self, hwnd: HWND) {
        if self.exiting.get() {
            return;
        }
        if self.renderer.borrow().is_none() {
            match D2dRenderer::new(self.dpi.get()) {
                Ok(mut r) => {
                    let mut rc = RECT::default();
                    unsafe {
                        let _ = GetClientRect(hwnd, &mut rc);
                    }
                    let w_px = (rc.right - rc.left).max(1) as u32;
                    let h_px = (rc.bottom - rc.top).max(1) as u32;
                    r.resize(w_px, h_px);
                    *self.renderer.borrow_mut() = Some(r);
                }
                Err(err) => {
                    self.state.borrow_mut().status_notice =
                        Some(format!("Renderer init failed: {err}"));
                    return;
                }
            }
        }
        let palette = {
            let mut p = self.palette.borrow_mut();
            *p.get_or_insert_with(ThemePalette::detect)
        };
        let st = self.state.borrow();
        let mut renderer_opt = self.renderer.borrow_mut();
        if let Some(renderer) = renderer_opt.as_mut() {
            renderer.render(hwnd, &st, &palette);
        }
    }

    fn persist_config(&self) {
        if !self.initialized.get() {
            return;
        }
        let path = self.config_path.borrow().clone();
        if path.as_os_str().is_empty() {
            return;
        }
        let cfg = self.state.borrow().config.clone();
        if let Err(err) = save_config_atomic(&path, &cfg) {
            self.state.borrow_mut().status_notice = Some(format!("Save failed: {err}"));
        }
    }

    fn update_tray_tooltip(&self) {
        let (master_muted, active_sinks) = {
            let st = self.state.borrow();
            (st.config.master_muted, st.active_streaming_count())
        };
        self.tray
            .borrow()
            .update_tooltip(master_muted, active_sinks);
    }

    fn send_cmd(&self, cmd: EngineCommand) {
        if let Some(engine) = self.engine.borrow().as_ref() {
            engine.send_command(cmd);
        }
    }

    fn drain_engine_events(&self) -> bool {
        self.drain_engine_events_inner(true)
    }

    fn drain_engine_events_inner(&self, update_default_tooltip: bool) -> bool {
        let mut events = Vec::new();
        if let Some(engine) = self.engine.borrow().as_ref() {
            while let Some(ev) = engine.try_recv_event() {
                events.push(ev);
            }
        }
        if events.is_empty() {
            return false;
        }
        let mut got_snapshot = false;
        {
            let mut st = self.state.borrow_mut();
            for ev in events {
                match ev {
                    EngineEvent::DevicesSnapshot {
                        capture_mode,
                        master_muted,
                        devices,
                    } => {
                        got_snapshot = true;
                        st.apply_devices_snapshot(capture_mode, master_muted, devices);
                    }
                    EngineEvent::SinkStateChanged {
                        endpoint_id,
                        state,
                        telemetry_slot,
                    } => {
                        st.apply_sink_state_changed(&endpoint_id, state, telemetry_slot);
                    }
                    EngineEvent::CaptureHealthChanged(mode) => {
                        st.capture_mode = mode;
                        st.relayout();
                    }
                }
            }
        }
        if got_snapshot {
            self.received_initial_snapshot.set(true);
            self.stop_bootstrap_timer();
        }
        if update_default_tooltip {
            self.update_tray_tooltip();
        }
        true
    }

    fn px_to_dip(&self, x_px: i32, y_px: i32) -> (f32, f32) {
        let scale = (self.dpi.get().max(96) as f32) / 96.0;
        ((x_px as f32) / scale, (y_px as f32) / scale)
    }

    fn invalidate(&self) {
        unsafe {
            let _ = InvalidateRect(self.hwnd, None, false);
        }
    }

    fn activate_control(&self, id: ControlId) {
        if self.exiting.get() {
            return;
        }
        match id {
            ControlId::MasterMute => {
                let (old, new) = {
                    let mut st = self.state.borrow_mut();
                    let old = st.config.master_muted;
                    st.config.master_muted = !old;
                    st.relayout();
                    (old, !old)
                };
                self.send_cmd(EngineCommand::SetMasterMute(new));
                self.update_tray_tooltip();
                self.persist_config();
                notify_toggle_changed(&self.uia_shared, id, old, new);
                notify_invoked(&self.uia_shared, id);
            }
            ControlId::HideToTray => {
                self.hide_to_tray();
            }
            ControlId::RetryCapture => {
                self.state.borrow_mut().status_notice = Some("Retrying capture...".to_string());
                self.send_cmd(EngineCommand::RetryCapture);
                notify_invoked(&self.uia_shared, id);
            }
            ControlId::ProfileDropdown => {
                self.show_profile_dropdown_menu();
            }
            ControlId::ProfileSave => {
                {
                    let mut st = self.state.borrow_mut();
                    st.snapshot_rows_into_active_profile();
                    st.status_notice = Some("Profile saved".to_string());
                    st.relayout();
                }
                self.persist_config();
                notify_invoked(&self.uia_shared, id);
            }
            ControlId::ProfileNew => {
                if self.prompt_open.get() {
                    return;
                }
                self.prompt_open.set(true);
                let prompted = prompt_new_profile_name(self.hwnd, &self.exiting);
                self.prompt_open.set(false);
                if self.exiting.get() {
                    return;
                }
                if let Some(name) = prompted {
                    let new_profile = {
                        let mut st = self.state.borrow_mut();
                        st.snapshot_rows_into_active_profile();
                        let base_sinks = st
                            .active_profile()
                            .map(|p| p.sinks.clone())
                            .unwrap_or_default();
                        let id_slug = unique_profile_id(&st.config.profiles, &name);
                        let profile = RoutingProfile {
                            id: id_slug.clone(),
                            name,
                            sinks: base_sinks,
                        };
                        st.config.profiles.push(profile.clone());
                        st.config.active_profile_id = id_slug;
                        st.rebuild_rows();
                        st.relayout();
                        st.status_notice = Some("Created new profile".to_string());
                        profile
                    };
                    self.send_cmd(EngineCommand::ApplyProfile(new_profile));
                    self.persist_config();
                    self.update_tray_tooltip();
                }
                notify_invoked(&self.uia_shared, id);
            }
            ControlId::ProfileDelete => {
                let applied = {
                    let mut st = self.state.borrow_mut();
                    if st.config.profiles.len() <= 1 {
                        None
                    } else {
                        let cur_id = st.config.active_profile_id.clone();
                        st.config.profiles.retain(|p| p.id != cur_id);
                        if let Some(first) = st.config.profiles.first().cloned() {
                            st.config.active_profile_id = first.id.clone();
                            st.rebuild_rows();
                            st.relayout();
                            st.status_notice = Some("Profile deleted".to_string());
                            Some(first)
                        } else {
                            None
                        }
                    }
                };
                if let Some(profile) = applied {
                    self.send_cmd(EngineCommand::ApplyProfile(profile));
                    self.persist_config();
                    self.update_tray_tooltip();
                }
                notify_invoked(&self.uia_shared, id);
            }
            ControlId::DeviceEnable(idx) => {
                let result = {
                    let mut st = self.state.borrow_mut();
                    if let Some(row) = st.rows.get_mut(idx) {
                        if !row.is_online || row.blocked_by_feedback_guard {
                            None
                        } else {
                            let old = row.enabled;
                            let new = !old;
                            row.enabled = new;
                            if !new {
                                row.runtime_state = crate::core::types::SinkRuntimeState::Inactive;
                                row.telemetry_slot = None;
                            } else if row.runtime_state
                                == crate::core::types::SinkRuntimeState::Inactive
                            {
                                row.runtime_state = crate::core::types::SinkRuntimeState::Starting;
                            }
                            let endpoint_id = row.endpoint_id.clone();
                            st.upsert_sink_in_active_profile(idx);
                            st.relayout();
                            Some((
                                old,
                                new,
                                EngineCommand::SetSinkEnabled {
                                    endpoint_id,
                                    enabled: new,
                                },
                            ))
                        }
                    } else {
                        None
                    }
                };
                let Some((old, new, cmd)) = result else {
                    return;
                };
                notify_toggle_changed(&self.uia_shared, id, old, new);
                self.send_cmd(cmd);
                self.persist_config();
                self.update_tray_tooltip();
            }
            ControlId::DeviceMute(idx) => {
                let result = {
                    let mut st = self.state.borrow_mut();
                    if let Some(row) = st.rows.get_mut(idx) {
                        if !row.is_online || row.blocked_by_feedback_guard {
                            None
                        } else {
                            let old = row.muted;
                            let new = !old;
                            row.muted = new;
                            let endpoint_id = row.endpoint_id.clone();
                            st.upsert_sink_in_active_profile(idx);
                            st.relayout();
                            Some((
                                old,
                                new,
                                EngineCommand::SetSinkMuted {
                                    endpoint_id,
                                    muted: new,
                                },
                            ))
                        }
                    } else {
                        None
                    }
                };
                let Some((old, new, cmd)) = result else {
                    return;
                };
                notify_toggle_changed(&self.uia_shared, id, old, new);
                self.send_cmd(cmd);
                self.persist_config();
            }
            ControlId::DeviceDelayMinus(idx) => {
                self.step_device_delay(idx, -10, true);
            }
            ControlId::DeviceDelayPlus(idx) => {
                self.step_device_delay(idx, 10, true);
            }
            ControlId::DeviceRemoveOffline(idx) => {
                let updated_profile = self.state.borrow_mut().remove_offline_row(idx);
                if let Some(profile) = updated_profile {
                    self.send_cmd(EngineCommand::ApplyProfile(profile));
                    self.persist_config();
                    self.update_tray_tooltip();
                    notify_invoked(&self.uia_shared, id);
                }
            }
            ControlId::StartWithWindows => {
                let desired = !self.state.borrow().config.app_settings.start_with_windows;
                match startup::current_exe_path()
                    .and_then(|exe| startup::set_start_with_windows(desired, &exe))
                {
                    Ok(()) => {
                        {
                            let mut st = self.state.borrow_mut();
                            st.config.app_settings.start_with_windows = desired;
                            st.status_notice = Some(if desired {
                                "Startup enabled".to_string()
                            } else {
                                "Startup disabled".to_string()
                            });
                            st.relayout();
                        }
                        self.persist_config();
                        notify_toggle_changed(&self.uia_shared, id, !desired, desired);
                    }
                    Err(err) => {
                        self.state.borrow_mut().status_notice = Some(err);
                    }
                }
            }
            ControlId::MinimizeToTrayOnClose => {
                let (old, new) = {
                    let mut st = self.state.borrow_mut();
                    let old = st.config.app_settings.minimize_to_tray_on_close;
                    st.config.app_settings.minimize_to_tray_on_close = !old;
                    st.relayout();
                    (old, !old)
                };
                self.persist_config();
                notify_toggle_changed(&self.uia_shared, id, old, new);
            }
            ControlId::DeviceVolume(_) | ControlId::DeviceDelayBar(_) => {}
        }
        self.invalidate();
    }

    fn set_device_volume(&self, idx: usize, volume_percent: u16, persist: bool) {
        let (old, new, endpoint_id) = {
            let mut st = self.state.borrow_mut();
            let Some(row) = st.rows.get_mut(idx) else {
                return;
            };
            let old = row.volume_percent;
            let new = volume_percent.min(MAX_VOLUME_PERCENT);
            if old == new {
                return;
            }
            row.volume_percent = new;
            let ep = row.endpoint_id.clone();
            st.upsert_sink_in_active_profile(idx);
            st.relayout();
            (old, new, ep)
        };
        self.send_cmd(EngineCommand::SetSinkVolume {
            endpoint_id,
            volume_percent: new,
        });
        if persist {
            self.persist_config();
        }
        notify_range_changed(
            &self.uia_shared,
            ControlId::DeviceVolume(idx),
            old as f64,
            new as f64,
        );
        self.invalidate();
    }

    fn step_device_volume(&self, idx: usize, delta: i32) {
        let cur = self
            .state
            .borrow()
            .rows
            .get(idx)
            .map(|r| r.volume_percent as i32)
            .unwrap_or(100);
        let next = (cur + delta).clamp(0, MAX_VOLUME_PERCENT as i32) as u16;
        self.set_device_volume(idx, next, true);
    }

    fn set_device_delay(&self, idx: usize, delay_ms: u16, persist: bool) {
        let (old, new, endpoint_id) = {
            let mut st = self.state.borrow_mut();
            let Some(row) = st.rows.get_mut(idx) else {
                return;
            };
            let old = row.delay_ms;
            let new = delay_ms.min(MAX_DELAY_MS);
            if old == new {
                return;
            }
            row.delay_ms = new;
            let ep = row.endpoint_id.clone();
            st.upsert_sink_in_active_profile(idx);
            st.relayout();
            (old, new, ep)
        };
        self.send_cmd(EngineCommand::SetSinkDelayMs {
            endpoint_id,
            delay_ms: new,
        });
        if persist {
            self.persist_config();
        }
        notify_range_changed(
            &self.uia_shared,
            ControlId::DeviceDelayBar(idx),
            old as f64,
            new as f64,
        );
        self.invalidate();
    }

    fn step_device_delay(&self, idx: usize, delta: i32, persist: bool) {
        let cur = self
            .state
            .borrow()
            .rows
            .get(idx)
            .map(|r| r.delay_ms as i32)
            .unwrap_or(0);
        let next = (cur + delta).clamp(0, MAX_DELAY_MS as i32) as u16;
        self.set_device_delay(idx, next, persist);
    }

    fn select_profile_by_id(&self, profile_id: &str) {
        let applied = {
            let mut st = self.state.borrow_mut();
            let Some(profile) = st
                .config
                .profiles
                .iter()
                .find(|p| p.id == profile_id)
                .cloned()
            else {
                return;
            };
            st.config.active_profile_id = profile.id.clone();
            st.profile_dirty = false;
            st.rebuild_rows();
            st.relayout();
            st.status_notice = Some(format!("Switched to '{}'", profile.name));
            profile
        };
        self.send_cmd(EngineCommand::ApplyProfile(applied));
        self.persist_config();
        self.update_tray_tooltip();
        self.invalidate();
    }

    fn show_profile_dropdown_menu(&self) {
        let (rect_dip, profiles, active_id) = {
            let st = self.state.borrow();
            let Some(ctrl) = st.control_by_id(ControlId::ProfileDropdown) else {
                return;
            };
            (
                ctrl.rect,
                st.config.profiles.clone(),
                st.config.active_profile_id.clone(),
            )
        };

        unsafe {
            let Ok(hmenu) = CreatePopupMenu() else {
                return;
            };
            for (i, p) in profiles.iter().enumerate() {
                let flags = MF_STRING
                    | if p.id == active_id {
                        MF_CHECKED
                    } else {
                        MF_UNCHECKED
                    };
                let wide: HSTRING = p.name.as_str().into();
                let _ = AppendMenuW(hmenu, flags, i + 1, &wide);
            }
            let scale = (self.dpi.get().max(96) as f32) / 96.0;
            let mut pt = POINT {
                x: (rect_dip.left * scale).round() as i32,
                y: (rect_dip.bottom * scale).round() as i32,
            };
            let _ = ClientToScreen(self.hwnd, &mut pt);
            let cmd = TrackPopupMenu(
                hmenu,
                TPM_RETURNCMD | TPM_LEFTALIGN | TPM_TOPALIGN | TPM_NONOTIFY,
                pt.x,
                pt.y,
                0,
                self.hwnd,
                None,
            );
            let _ = DestroyMenu(hmenu);
            if cmd.0 > 0 && !self.exiting.get() {
                if let Some(selected) = profiles.get((cmd.0 - 1) as usize) {
                    self.select_profile_by_id(&selected.id);
                }
            }
        }
    }

    fn handle_tray_action(&self, action: TrayAction) {
        if self.exiting.get() {
            return;
        }
        match action {
            TrayAction::OpenWindow => self.show_window(),
            TrayAction::ToggleMasterMute => self.activate_control(ControlId::MasterMute),
            TrayAction::SelectProfile(profile_id) => self.select_profile_by_id(&profile_id),
            TrayAction::ToggleDevice(endpoint_id) => {
                let row_idx = self
                    .state
                    .borrow()
                    .rows
                    .iter()
                    .position(|r| r.endpoint_id.eq_ignore_ascii_case(&endpoint_id));
                if let Some(idx) = row_idx {
                    self.activate_control(ControlId::DeviceEnable(idx));
                }
            }
            TrayAction::ExitApp => self.request_exit(),
        }
    }

    fn process_pending_uia_actions(&self) {
        if self.exiting.get() {
            return;
        }
        while let Some(action) = self.uia_shared.pop_action() {
            match action {
                UiaAction::Invoke(id) | UiaAction::Toggle(id) => self.activate_control(id),
                UiaAction::SetRangeValue(id, val) => match id {
                    ControlId::DeviceVolume(idx) => {
                        let clamped = val.round().clamp(0.0, MAX_VOLUME_PERCENT as f64) as u16;
                        self.set_device_volume(idx, clamped, true);
                    }
                    ControlId::DeviceDelayBar(idx) => {
                        let clamped = val.round().clamp(0.0, MAX_DELAY_MS as f64) as u16;
                        self.set_device_delay(idx, clamped, true);
                    }
                    _ => {}
                },
                UiaAction::SetFocus(id) => {
                    {
                        let mut st = self.state.borrow_mut();
                        st.focused = Some(id);
                        st.focus_via_keyboard = true;
                        st.ensure_control_visible(id);
                    }
                    notify_focus_changed(&self.uia_shared, id);
                    self.invalidate();
                }
            }
        }
    }

    fn update_slider_from_x(&self, drag: ActiveDrag, x_dip: f32, y_dip: f32) {
        match drag {
            ActiveDrag::VolumeSlider { row } => {
                let rect = self
                    .state
                    .borrow()
                    .control_by_id(ControlId::DeviceVolume(row))
                    .map(|c| c.rect);
                if let Some(r) = rect {
                    let usable_left = r.left + 6.0;
                    let usable_w = (r.width() - 12.0).max(1.0);
                    let norm = ((x_dip - usable_left) / usable_w).clamp(0.0, 1.0);
                    let vol = (norm * (MAX_VOLUME_PERCENT as f32)).round() as u16;
                    self.set_device_volume(row, vol, false);
                }
            }
            ActiveDrag::DelayBar { row } => {
                let rect = self
                    .state
                    .borrow()
                    .control_by_id(ControlId::DeviceDelayBar(row))
                    .map(|c| c.rect);
                if let Some(r) = rect {
                    let norm = ((x_dip - r.left) / r.width().max(1.0)).clamp(0.0, 1.0);
                    let delay = (norm * (MAX_DELAY_MS as f32)).round() as u16;
                    self.set_device_delay(row, delay, false);
                }
            }
            ActiveDrag::Scrollbar { grab_offset_y } => {
                let mut st = self.state.borrow_mut();
                if let (Some(track), Some(thumb)) = (st.scrollbar_track, st.scrollbar_thumb) {
                    let travel = (track.height() - thumb.height()).max(1.0);
                    let scale = (self.dpi.get().max(96) as f32) / 96.0;
                    let grab_dip = (grab_offset_y as f32) / scale;
                    let desired_top = (y_dip - grab_dip - track.top).clamp(0.0, travel);
                    st.scroll_offset_dip = (desired_top / travel) * st.max_scroll_dip;
                    st.relayout();
                }
                drop(st);
                self.invalidate();
            }
        }
    }
}

unsafe extern "system" fn main_wnd_proc(
    hwnd: HWND,
    msg: u32,
    wparam: WPARAM,
    lparam: LPARAM,
) -> LRESULT {
    let ptr = GetWindowLongPtrW(hwnd, GWLP_USERDATA) as *const WindowApp;
    if ptr.is_null() {
        return DefWindowProcW(hwnd, msg, wparam, lparam);
    }
    if msg == WM_NCDESTROY {
        SetWindowLongPtrW(hwnd, GWLP_USERDATA, 0);
        let _ = Rc::from_raw(ptr);
        return LRESULT(0);
    }
    Rc::increment_strong_count(ptr);
    let app = Rc::from_raw(ptr);

    if app.show_window_msg != 0 && msg == app.show_window_msg {
        app.show_window();
        return LRESULT(0);
    }
    let taskbar_msg = app.tray.borrow().taskbar_created_msg;
    if taskbar_msg != 0 && msg == taskbar_msg {
        app.tray.borrow_mut().add_or_readd();
        app.update_tray_tooltip();
        return LRESULT(0);
    }

    match msg {
        WM_TIMER => {
            if wparam.0 == DEFERRED_INIT_TIMER_ID {
                let _ = KillTimer(hwnd, DEFERRED_INIT_TIMER_ID);
                if !app.exiting.get() && app.ensure_initialized() {
                    let start_minimized = {
                        let st = app.state.borrow();
                        app.cli_minimized || st.config.app_settings.start_minimized
                    };
                    if !start_minimized && !app.visible.get() && !app.exiting.get() {
                        app.show_window();
                    }
                }
            } else if wparam.0 == TELEMETRY_TIMER_ID && app.visible.get() && !app.exiting.get() {
                app.drain_engine_events();
                if let Some(engine) = app.engine.borrow().as_ref() {
                    app.state
                        .borrow_mut()
                        .sync_from_telemetry(engine.telemetry());
                }
                app.invalidate();
            } else if wparam.0 == BOOTSTRAP_TIMER_ID && !app.exiting.get() {
                app.drain_engine_events();
                let ticks = app.bootstrap_ticks.get().saturating_add(1);
                app.bootstrap_ticks.set(ticks);
                if app.received_initial_snapshot.get()
                    || app.visible.get()
                    || ticks >= BOOTSTRAP_MAX_TICKS
                {
                    app.stop_bootstrap_timer();
                }
            }
            LRESULT(0)
        }
        WM_PAINT => {
            app.paint_window(hwnd);
            let _ = ValidateRect(hwnd, None);
            LRESULT(0)
        }
        WM_SIZE => {
            app.sync_viewport_size();
            app.invalidate();
            LRESULT(0)
        }
        WM_DPICHANGED => {
            let new_dpi = ((wparam.0 & 0xFFFF) as u32).max(96);
            app.dpi.set(new_dpi);
            if let Some(renderer) = app.renderer.borrow_mut().as_mut() {
                renderer.set_dpi(new_dpi);
            }
            let suggested = &*(lparam.0 as *const RECT);
            let _ = SetWindowPos(
                hwnd,
                None,
                suggested.left,
                suggested.top,
                suggested.right - suggested.left,
                suggested.bottom - suggested.top,
                SWP_NOZORDER | SWP_NOACTIVATE,
            );
            app.sync_viewport_size();
            app.invalidate();
            LRESULT(0)
        }
        WM_GETMINMAXINFO => {
            let mmi = &mut *(lparam.0 as *mut MINMAXINFO);
            let scale = (app.dpi.get().max(96) as f32) / 96.0;
            mmi.ptMinTrackSize.x = (640.0 * scale).round() as i32;
            mmi.ptMinTrackSize.y = (460.0 * scale).round() as i32;
            LRESULT(0)
        }
        WM_THEMECHANGED | WM_SYSCOLORCHANGE => {
            let detected = ThemePalette::detect();
            apply_titlebar_theme(hwnd, &detected);
            *app.palette.borrow_mut() = Some(detected);
            app.invalidate();
            LRESULT(0)
        }
        WM_GETOBJECT => {
            if (lparam.0 as i32) == UiaRootObjectId {
                let _ = app.ensure_com_sta();
                let root = create_root_provider(Rc::clone(&app.uia_shared));
                return UiaReturnRawElementProvider(hwnd, wparam, lparam, &root);
            }
            DefWindowProcW(hwnd, msg, wparam, lparam)
        }
        WM_UIA_ACTION => {
            app.process_pending_uia_actions();
            LRESULT(0)
        }
        WM_TRAY_CALLBACK => {
            let event = (lparam.0 & 0xFFFF) as u32;
            match event {
                WM_LBUTTONUP | WM_LBUTTONDBLCLK => {
                    if app.visible.get() {
                        app.hide_to_tray();
                    } else {
                        app.show_window();
                    }
                }
                WM_RBUTTONUP => {
                    if !app.ensure_initialized() {
                        return LRESULT(0);
                    }
                    app.drain_engine_events();
                    let model = {
                        let st = app.state.borrow();
                        TrayMenuModel::from_state(&st)
                    };
                    let action = TrayManager::show_context_menu_for_hwnd(app.hwnd, &model);
                    if let Some(act) = action {
                        app.handle_tray_action(act);
                    }
                }
                _ => {}
            }
            LRESULT(0)
        }
        WM_MOUSEMOVE => {
            if !app.tracking_mouse_leave.get() {
                let mut tme = TRACKMOUSEEVENT {
                    cbSize: std::mem::size_of::<TRACKMOUSEEVENT>() as u32,
                    dwFlags: TME_LEAVE,
                    hwndTrack: hwnd,
                    dwHoverTime: 0,
                };
                if TrackMouseEvent(&mut tme).is_ok() {
                    app.tracking_mouse_leave.set(true);
                }
            }
            let x_px = (lparam.0 & 0xFFFF) as i16 as i32;
            let y_px = ((lparam.0 >> 16) & 0xFFFF) as i16 as i32;
            let (x_dip, y_dip) = app.px_to_dip(x_px, y_px);

            let drag = app.state.borrow().active_drag;
            if let Some(d) = drag {
                app.update_slider_from_x(d, x_dip, y_dip);
                return LRESULT(0);
            }

            let hit = app.state.borrow().hit_test_control(x_dip, y_dip);
            let mut st = app.state.borrow_mut();
            if st.hovered != hit {
                st.hovered = hit;
                drop(st);
                app.invalidate();
            }
            LRESULT(0)
        }
        WM_MOUSELEAVE => {
            app.tracking_mouse_leave.set(false);
            let mut st = app.state.borrow_mut();
            if st.hovered.is_some() {
                st.hovered = None;
                drop(st);
                app.invalidate();
            }
            LRESULT(0)
        }
        WM_LBUTTONDOWN => {
            let _ = SetFocus(hwnd);
            let x_px = (lparam.0 & 0xFFFF) as i16 as i32;
            let y_px = ((lparam.0 >> 16) & 0xFFFF) as i16 as i32;
            let (x_dip, y_dip) = app.px_to_dip(x_px, y_px);

            // Check scrollbar thumb / track first
            let scroll_hit = {
                let st = app.state.borrow();
                if let (Some(track), Some(thumb)) = (st.scrollbar_track, st.scrollbar_thumb) {
                    if thumb.contains(x_dip, y_dip) {
                        let scale = (app.dpi.get().max(96) as f32) / 96.0;
                        Some((true, ((y_dip - thumb.top) * scale).round() as i32))
                    } else if track.contains(x_dip, y_dip) {
                        Some((false, 0))
                    } else {
                        None
                    }
                } else {
                    None
                }
            };
            if let Some((on_thumb, grab_y)) = scroll_hit {
                if on_thumb {
                    app.state.borrow_mut().active_drag = Some(ActiveDrag::Scrollbar {
                        grab_offset_y: grab_y,
                    });
                    let _ = SetCapture(hwnd);
                } else {
                    let drag = ActiveDrag::Scrollbar { grab_offset_y: 14 };
                    app.update_slider_from_x(drag, x_dip, y_dip);
                }
                return LRESULT(0);
            }

            let hit = app.state.borrow().hit_test_control(x_dip, y_dip);
            if let Some(id) = hit {
                {
                    let mut st = app.state.borrow_mut();
                    st.focused = Some(id);
                    st.focus_via_keyboard = false;
                }
                match id {
                    ControlId::DeviceVolume(row) => {
                        let enabled = app
                            .state
                            .borrow()
                            .control_by_id(id)
                            .map(|c| c.enabled)
                            .unwrap_or(false);
                        if enabled {
                            let drag = ActiveDrag::VolumeSlider { row };
                            app.state.borrow_mut().active_drag = Some(drag);
                            let _ = SetCapture(hwnd);
                            app.update_slider_from_x(drag, x_dip, y_dip);
                        }
                    }
                    ControlId::DeviceDelayBar(row) => {
                        let enabled = app
                            .state
                            .borrow()
                            .control_by_id(id)
                            .map(|c| c.enabled)
                            .unwrap_or(false);
                        if enabled {
                            let drag = ActiveDrag::DelayBar { row };
                            app.state.borrow_mut().active_drag = Some(drag);
                            let _ = SetCapture(hwnd);
                            app.update_slider_from_x(drag, x_dip, y_dip);
                        }
                    }
                    _ => {
                        app.activate_control(id);
                    }
                }
            } else {
                app.state.borrow_mut().focus_via_keyboard = false;
                app.invalidate();
            }
            LRESULT(0)
        }
        WM_LBUTTONUP => {
            let drag = app.state.borrow_mut().active_drag.take();
            if let Some(d) = drag {
                let _ = ReleaseCapture();
                if matches!(
                    d,
                    ActiveDrag::VolumeSlider { .. } | ActiveDrag::DelayBar { .. }
                ) {
                    app.persist_config();
                }
            }
            LRESULT(0)
        }
        WM_CAPTURECHANGED => {
            let drag = app.state.borrow_mut().active_drag.take();
            if let Some(d) = drag {
                if matches!(
                    d,
                    ActiveDrag::VolumeSlider { .. } | ActiveDrag::DelayBar { .. }
                ) {
                    app.persist_config();
                }
            }
            LRESULT(0)
        }
        WM_MOUSEWHEEL => {
            let delta = ((wparam.0 >> 16) as i16) as f32;
            let step = -(delta / 120.0) * 36.0;
            let mut st = app.state.borrow_mut();
            if st.max_scroll_dip > 0.0 {
                st.scroll_offset_dip = (st.scroll_offset_dip + step).clamp(0.0, st.max_scroll_dip);
                st.relayout();
                drop(st);
                app.invalidate();
            }
            LRESULT(0)
        }
        WM_KEYDOWN => {
            let vk = wparam.0 as u16;
            let shift_down = (GetKeyState(VK_SHIFT.0 as i32) as u16 & 0x8000) != 0;
            let ctrl_down = (GetKeyState(VK_CONTROL.0 as i32) as u16 & 0x8000) != 0;

            if ctrl_down && vk == VK_M.0 {
                app.activate_control(ControlId::MasterMute);
                return LRESULT(0);
            }
            if vk == VK_ESCAPE.0 {
                app.hide_to_tray();
                return LRESULT(0);
            }
            if vk == VK_TAB.0 {
                let next = app.state.borrow_mut().move_focus(!shift_down);
                if let Some(id) = next {
                    notify_focus_changed(&app.uia_shared, id);
                }
                app.invalidate();
                return LRESULT(0);
            }

            let focused = app.state.borrow().focused;
            if let Some(id) = focused {
                match vk {
                    x if x == VK_SPACE.0 || x == VK_RETURN.0 => {
                        app.activate_control(id);
                    }
                    x if x == VK_LEFT.0 || x == VK_RIGHT.0 || x == VK_PRIOR.0 || x == VK_NEXT.0 => {
                        let delta = match x {
                            k if k == VK_LEFT.0 => -1,
                            k if k == VK_RIGHT.0 => 1,
                            k if k == VK_PRIOR.0 => 10, // PageUp
                            _ => -10,                   // PageDown
                        };
                        match id {
                            ControlId::DeviceVolume(idx) => app.step_device_volume(idx, delta),
                            ControlId::DeviceDelayBar(idx) => {
                                app.step_device_delay(idx, delta, true)
                            }
                            _ => {}
                        }
                    }
                    _ => {}
                }
            }
            LRESULT(0)
        }
        WM_QUERYENDSESSION => LRESULT(1),
        WM_ENDSESSION => {
            if wparam.0 != 0 {
                app.ensure_initialized();
                app.request_exit();
            }
            LRESULT(0)
        }
        WM_CLOSE => {
            let hide_on_close = app
                .state
                .borrow()
                .config
                .app_settings
                .minimize_to_tray_on_close;
            if hide_on_close && !app.exiting.get() {
                app.hide_to_tray();
            } else {
                app.request_exit();
            }
            LRESULT(0)
        }
        WM_DESTROY => {
            app.cleanup_on_destroy();
            PostQuitMessage(0);
            LRESULT(0)
        }
        _ => DefWindowProcW(hwnd, msg, wparam, lparam),
    }
}

#[inline]
fn mul_div(val: i32, num: i32, den: i32) -> i32 {
    if den == 0 {
        return val;
    }
    ((i64::from(val) * i64::from(num) + i64::from(den / 2)) / i64::from(den)) as i32
}

fn unique_profile_id(existing: &[RoutingProfile], name: &str) -> String {
    let mut slug: String = name
        .chars()
        .map(|c| {
            if c.is_ascii_alphanumeric() {
                c.to_ascii_lowercase()
            } else {
                '-'
            }
        })
        .collect();
    while slug.contains("--") {
        slug = slug.replace("--", "-");
    }
    let slug = slug.trim_matches('-').to_string();
    let base = if slug.is_empty() {
        "profile".to_string()
    } else {
        slug
    };
    if !existing.iter().any(|p| p.id == base) {
        return base;
    }
    let mut n = 2usize;
    loop {
        let candidate = format!("{base}-{n}");
        if !existing.iter().any(|p| p.id == candidate) {
            return candidate;
        }
        n += 1;
    }
}

struct PromptDialogState {
    edit_hwnd: HWND,
    result: Option<String>,
    done: bool,
}

fn prompt_new_profile_name(parent: HWND, parent_exiting: &Cell<bool>) -> Option<String> {
    unsafe {
        if parent_exiting.get() || !IsWindow(parent).as_bool() {
            return None;
        }
        let Ok(hinstance) = GetModuleHandleW(None) else {
            return None;
        };
        let class_name = w!("VelAstra.MultiAudio.ProfilePrompt");
        let wc = WNDCLASSEXW {
            cbSize: std::mem::size_of::<WNDCLASSEXW>() as u32,
            style: CS_HREDRAW | CS_VREDRAW,
            lpfnWndProc: Some(prompt_wnd_proc),
            hInstance: hinstance.into(),
            hCursor: LoadCursorW(None, IDC_ARROW).unwrap_or_default(),
            hbrBackground: HBRUSH((windows::Win32::Graphics::Gdi::COLOR_BTNFACE.0 + 1) as *mut _),
            lpszClassName: class_name,
            ..Default::default()
        };
        let _ = RegisterClassExW(&wc);

        let dpi = GetDpiForWindow(parent).max(96) as i32;
        let s = |v: i32| mul_div(v, dpi, 96);

        let mut parent_rc = RECT::default();
        let _ = GetWindowRect(parent, &mut parent_rc);
        let dlg_w = s(340);
        let dlg_h = s(148);
        let x = parent_rc.left + ((parent_rc.right - parent_rc.left) - dlg_w) / 2;
        let y = parent_rc.top + ((parent_rc.bottom - parent_rc.top) - dlg_h) / 2;

        let Ok(dlg) = CreateWindowExW(
            WINDOW_EX_STYLE(WS_EX_DLGMODALFRAME.0),
            class_name,
            w!("New Routing Profile"),
            WINDOW_STYLE(WS_POPUP.0 | WS_CAPTION.0 | WS_SYSMENU.0 | WS_VISIBLE.0),
            x,
            y,
            dlg_w,
            dlg_h,
            parent,
            None,
            hinstance,
            None,
        ) else {
            return None;
        };

        let scaled_font = CreateFontW(
            -s(12),
            0,
            0,
            0,
            FW_NORMAL.0 as i32,
            0,
            0,
            0,
            DEFAULT_CHARSET.0 as u32,
            OUT_DEFAULT_PRECIS.0 as u32,
            CLIP_DEFAULT_PRECIS.0 as u32,
            CLEARTYPE_QUALITY.0 as u32,
            DEFAULT_PITCH.0 as u32,
            w!("Segoe UI"),
        );
        let font_lparam = if !scaled_font.is_invalid() {
            WPARAM(scaled_font.0 as usize)
        } else {
            WPARAM(GetStockObject(DEFAULT_GUI_FONT).0 as usize)
        };

        let label = CreateWindowExW(
            WINDOW_EX_STYLE(0),
            w!("STATIC"),
            w!("Profile name:"),
            WINDOW_STYLE(WS_CHILD.0 | WS_VISIBLE.0),
            s(14),
            s(14),
            s(296),
            s(18),
            dlg,
            None,
            hinstance,
            None,
        );
        if let Ok(lbl) = label {
            let _ = SendMessageW(lbl, WM_SETFONT, font_lparam, LPARAM(1));
        }

        let Ok(edit) = CreateWindowExW(
            WINDOW_EX_STYLE(0),
            w!("EDIT"),
            w!("Custom Profile"),
            WINDOW_STYLE(
                WS_CHILD.0 | WS_VISIBLE.0 | WS_BORDER.0 | WS_TABSTOP.0 | (ES_AUTOHSCROLL as u32),
            ),
            s(14),
            s(36),
            s(296),
            s(24),
            dlg,
            HMENU(101 as *mut _),
            hinstance,
            None,
        ) else {
            let _ = DestroyWindow(dlg);
            if !scaled_font.is_invalid() {
                let _ = DeleteObject(scaled_font);
            }
            return None;
        };
        let _ = SendMessageW(edit, WM_SETFONT, font_lparam, LPARAM(1));

        let ok_btn = CreateWindowExW(
            WINDOW_EX_STYLE(0),
            w!("BUTTON"),
            w!("Create"),
            WINDOW_STYLE(WS_CHILD.0 | WS_VISIBLE.0 | WS_TABSTOP.0 | (BS_DEFPUSHBUTTON as u32)),
            s(142),
            s(74),
            s(80),
            s(26),
            dlg,
            HMENU(IDOK.0 as usize as *mut _),
            hinstance,
            None,
        );
        if let Ok(b) = ok_btn {
            let _ = SendMessageW(b, WM_SETFONT, font_lparam, LPARAM(1));
        }

        let cancel_btn = CreateWindowExW(
            WINDOW_EX_STYLE(0),
            w!("BUTTON"),
            w!("Cancel"),
            WINDOW_STYLE(WS_CHILD.0 | WS_VISIBLE.0 | WS_TABSTOP.0 | (BS_PUSHBUTTON as u32)),
            s(230),
            s(74),
            s(80),
            s(26),
            dlg,
            HMENU(2usize as *mut _),
            hinstance,
            None,
        );
        if let Ok(b) = cancel_btn {
            let _ = SendMessageW(b, WM_SETFONT, font_lparam, LPARAM(1));
        }

        let mut state = Box::new(PromptDialogState {
            edit_hwnd: edit,
            result: None,
            done: false,
        });
        SetWindowLongPtrW(
            dlg,
            GWLP_USERDATA,
            (&mut *state as *mut PromptDialogState) as isize,
        );

        let _ = EnableWindow(parent, false);
        let _ = SetFocus(edit);

        let mut msg = MSG::default();
        while !state.done
            && !parent_exiting.get()
            && IsWindow(parent).as_bool()
            && IsWindow(dlg).as_bool()
        {
            let ret = GetMessageW(&mut msg, None, 0, 0);
            if ret.0 <= 0 {
                if ret.0 == 0 {
                    PostQuitMessage(msg.wParam.0 as i32);
                }
                break;
            }
            if parent_exiting.get() || !IsWindow(parent).as_bool() {
                break;
            }
            if msg.message == WM_KEYDOWN && (msg.hwnd == dlg || IsChild(dlg, msg.hwnd).as_bool()) {
                if msg.wParam.0 as u16 == VK_RETURN.0 {
                    let _ = SendMessageW(dlg, WM_COMMAND, WPARAM(IDOK.0 as usize), LPARAM(0));
                    continue;
                } else if msg.wParam.0 as u16 == VK_ESCAPE.0 {
                    let _ = SendMessageW(dlg, WM_COMMAND, WPARAM(2), LPARAM(0));
                    continue;
                }
            } else if msg.message == WM_CHAR
                && msg.wParam.0 == 13
                && (msg.hwnd == dlg || IsChild(dlg, msg.hwnd).as_bool())
            {
                continue;
            }
            if IsDialogMessageW(dlg, &msg).as_bool() {
                continue;
            }
            let _ = TranslateMessage(&msg);
            DispatchMessageW(&msg);
        }

        let parent_alive = !parent_exiting.get() && IsWindow(parent).as_bool();
        if parent_alive {
            let _ = EnableWindow(parent, true);
            let _ = SetForegroundWindow(parent);
        }
        if IsWindow(dlg).as_bool() {
            SetWindowLongPtrW(dlg, GWLP_USERDATA, 0);
            let _ = DestroyWindow(dlg);
        }
        if !scaled_font.is_invalid() {
            let _ = DeleteObject(scaled_font);
        }
        if parent_alive {
            state.result.take()
        } else {
            None
        }
    }
}

unsafe extern "system" fn prompt_wnd_proc(
    hwnd: HWND,
    msg: u32,
    wparam: WPARAM,
    lparam: LPARAM,
) -> LRESULT {
    let ptr = GetWindowLongPtrW(hwnd, GWLP_USERDATA) as *mut PromptDialogState;
    if ptr.is_null() {
        return DefWindowProcW(hwnd, msg, wparam, lparam);
    }
    if msg == WM_NCDESTROY {
        SetWindowLongPtrW(hwnd, GWLP_USERDATA, 0);
        return DefWindowProcW(hwnd, msg, wparam, lparam);
    }
    let st = &mut *ptr;
    match msg {
        WM_CREATE => LRESULT(0),
        WM_COMMAND => {
            let cmd_id = (wparam.0 & 0xFFFF) as i32;
            if cmd_id == IDOK.0 {
                let mut buf = [0u16; 128];
                let len = GetWindowTextW(st.edit_hwnd, &mut buf);
                if len > 0 {
                    let text = String::from_utf16_lossy(&buf[..len as usize])
                        .trim()
                        .to_string();
                    if !text.is_empty() {
                        st.result = Some(text);
                    }
                }
                st.done = true;
                return LRESULT(0);
            } else if cmd_id == 2 {
                st.result = None;
                st.done = true;
                return LRESULT(0);
            }
            DefWindowProcW(hwnd, msg, wparam, lparam)
        }
        WM_CLOSE => {
            st.result = None;
            st.done = true;
            LRESULT(0)
        }
        WM_DESTROY => {
            st.done = true;
            LRESULT(0)
        }
        _ => DefWindowProcW(hwnd, msg, wparam, lparam),
    }
}

fn apply_titlebar_theme(hwnd: HWND, palette: &ThemePalette) {
    let use_dark = BOOL::from(palette.kind == ThemeKind::Dark);
    unsafe {
        let _ = DwmSetWindowAttribute(
            hwnd,
            DWMWA_USE_IMMERSIVE_DARK_MODE,
            (&use_dark as *const BOOL).cast(),
            std::mem::size_of::<BOOL>() as u32,
        );
    }
}
