use crate::ui::controls::{ControlId, ControlRole, DipRect, UiState};
use std::cell::RefCell;
use std::collections::VecDeque;
use std::ffi::c_void;
use std::mem::MaybeUninit;
use std::rc::Rc;
use std::sync::atomic::{AtomicU32, Ordering};
use windows::core::{IUnknown, IUnknown_Vtbl, Interface, GUID, HRESULT, VARIANT};
use windows::Win32::Foundation::{BOOL, E_NOINTERFACE, E_POINTER, HWND, POINT, RECT, S_OK};
use windows::Win32::Graphics::Gdi::{ClientToScreen, ScreenToClient};
use windows::Win32::System::Com::SAFEARRAY;
use windows::Win32::UI::Accessibility::{
    IInvokeProvider, IInvokeProvider_Vtbl, IRangeValueProvider, IRangeValueProvider_Vtbl,
    IRawElementProviderFragment, IRawElementProviderFragmentRoot,
    IRawElementProviderFragmentRoot_Vtbl, IRawElementProviderFragment_Vtbl,
    IRawElementProviderSimple, IRawElementProviderSimple_Vtbl, IToggleProvider,
    IToggleProvider_Vtbl, NavigateDirection, NavigateDirection_FirstChild,
    NavigateDirection_LastChild, NavigateDirection_NextSibling, NavigateDirection_Parent,
    NavigateDirection_PreviousSibling, ProviderOptions, ProviderOptions_ServerSideProvider,
    ProviderOptions_UseComThreading, ToggleState, ToggleState_Off, ToggleState_On,
    UIA_AutomationFocusChangedEventId, UIA_ButtonControlTypeId, UIA_CheckBoxControlTypeId,
    UIA_ComboBoxControlTypeId, UIA_ControlTypePropertyId, UIA_HasKeyboardFocusPropertyId,
    UIA_InvokePatternId, UIA_Invoke_InvokedEventId, UIA_IsEnabledPropertyId,
    UIA_IsKeyboardFocusablePropertyId, UIA_NamePropertyId, UIA_RangeValuePatternId,
    UIA_RangeValueValuePropertyId, UIA_SliderControlTypeId, UIA_TogglePatternId,
    UIA_ToggleToggleStatePropertyId, UIA_WindowControlTypeId, UiaAppendRuntimeId,
    UiaClientsAreListening, UiaHostProviderFromHwnd, UiaRaiseAutomationEvent,
    UiaRaiseAutomationPropertyChangedEvent, UiaRect, UIA_PATTERN_ID, UIA_PROPERTY_ID,
};
use windows::Win32::UI::HiDpi::GetDpiForWindow;
use windows::Win32::UI::WindowsAndMessaging::{GetClientRect, PostMessageW, WM_APP};

pub const WM_UIA_ACTION: u32 = WM_APP + 2;
const VT_I4_U16: u16 = 3;

#[link(name = "oleaut32")]
extern "system" {
    fn SafeArrayCreateVector(vt: u16, llbound: i32, celements: u32) -> *mut SAFEARRAY;
    fn SafeArrayPutElement(
        psa: *mut SAFEARRAY,
        rgindices: *const i32,
        pv: *const c_void,
    ) -> HRESULT;
}

#[derive(Debug, Clone)]
pub enum UiaAction {
    Invoke(ControlId),
    Toggle(ControlId),
    SetRangeValue(ControlId, f64),
    SetFocus(ControlId),
}

pub struct UiaShared {
    pub hwnd: HWND,
    pub state: Rc<RefCell<UiState>>,
    pub pending_actions: RefCell<VecDeque<UiaAction>>,
}

impl UiaShared {
    pub fn new(hwnd: HWND, state: Rc<RefCell<UiState>>) -> Rc<Self> {
        Rc::new(Self {
            hwnd,
            state,
            pending_actions: RefCell::new(VecDeque::new()),
        })
    }

    pub fn push_action(&self, action: UiaAction) {
        self.pending_actions.borrow_mut().push_back(action);
        unsafe {
            let _ = PostMessageW(self.hwnd, WM_UIA_ACTION, None, None);
        }
    }

    pub fn pop_action(&self) -> Option<UiaAction> {
        self.pending_actions.borrow_mut().pop_front()
    }
}

pub fn create_root_provider(shared: Rc<UiaShared>) -> IRawElementProviderSimple {
    RootUiaCom::new_simple(shared)
}

pub fn notify_focus_changed(shared: &Rc<UiaShared>, id: ControlId) {
    unsafe {
        if !UiaClientsAreListening().as_bool() {
            return;
        }
        let provider = ControlUiaCom::new_simple(Rc::clone(shared), id);
        let _ = UiaRaiseAutomationEvent(&provider, UIA_AutomationFocusChangedEventId);
    }
}

pub fn notify_invoked(shared: &Rc<UiaShared>, id: ControlId) {
    unsafe {
        if !UiaClientsAreListening().as_bool() {
            return;
        }
        let provider = ControlUiaCom::new_simple(Rc::clone(shared), id);
        let _ = UiaRaiseAutomationEvent(&provider, UIA_Invoke_InvokedEventId);
    }
}

pub fn notify_toggle_changed(shared: &Rc<UiaShared>, id: ControlId, old: bool, new: bool) {
    unsafe {
        if !UiaClientsAreListening().as_bool() {
            return;
        }
        let provider = ControlUiaCom::new_simple(Rc::clone(shared), id);
        let old_v = VARIANT::from(if old {
            ToggleState_On.0
        } else {
            ToggleState_Off.0
        });
        let new_v = VARIANT::from(if new {
            ToggleState_On.0
        } else {
            ToggleState_Off.0
        });
        let _ = UiaRaiseAutomationPropertyChangedEvent(
            &provider,
            UIA_ToggleToggleStatePropertyId,
            &old_v,
            &new_v,
        );
    }
}

pub fn notify_range_changed(shared: &Rc<UiaShared>, id: ControlId, old: f64, new: f64) {
    unsafe {
        if !UiaClientsAreListening().as_bool() {
            return;
        }
        let provider = ControlUiaCom::new_simple(Rc::clone(shared), id);
        let _ = UiaRaiseAutomationPropertyChangedEvent(
            &provider,
            UIA_RangeValueValuePropertyId,
            &VARIANT::from(old),
            &VARIANT::from(new),
        );
    }
}

fn dip_rect_to_screen_uia(hwnd: HWND, r: DipRect) -> UiaRect {
    unsafe {
        let dpi = GetDpiForWindow(hwnd).max(96) as f64;
        let scale = dpi / 96.0;
        let mut top_left = POINT {
            x: (r.left as f64 * scale).round() as i32,
            y: (r.top as f64 * scale).round() as i32,
        };
        let _ = ClientToScreen(hwnd, &mut top_left);
        UiaRect {
            left: top_left.x as f64,
            top: top_left.y as f64,
            width: (r.width() as f64 * scale).max(1.0),
            height: (r.height() as f64 * scale).max(1.0),
        }
    }
}

fn make_child_runtime_id(runtime_id: i32) -> *mut SAFEARRAY {
    unsafe {
        let sa = SafeArrayCreateVector(VT_I4_U16, 0, 2);
        if sa.is_null() {
            return std::ptr::null_mut();
        }
        let append_id = UiaAppendRuntimeId as i32;
        let idx0 = 0i32;
        let idx1 = 1i32;
        let _ = SafeArrayPutElement(sa, &idx0, (&append_id as *const i32).cast());
        let _ = SafeArrayPutElement(sa, &idx1, (&runtime_id as *const i32).cast());
        sa
    }
}

// ============================================================================
// Root UIA COM Provider
// ============================================================================

#[repr(C)]
struct RootUiaCom {
    v_simple: *const IRawElementProviderSimple_Vtbl,
    v_fragment: *const IRawElementProviderFragment_Vtbl,
    v_root: *const IRawElementProviderFragmentRoot_Vtbl,
    ref_count: AtomicU32,
    shared: Rc<UiaShared>,
}

const fn root_simple_vtbl<const SLOT: usize>() -> IRawElementProviderSimple_Vtbl {
    IRawElementProviderSimple_Vtbl {
        base__: IUnknown_Vtbl {
            QueryInterface: root_qi::<SLOT>,
            AddRef: root_add_ref::<SLOT>,
            Release: root_release::<SLOT>,
        },
        ProviderOptions: root_provider_options,
        GetPatternProvider: root_get_pattern_provider,
        GetPropertyValue: root_get_property_value,
        HostRawElementProvider: root_host_provider,
    }
}

const fn root_fragment_vtbl<const SLOT: usize>() -> IRawElementProviderFragment_Vtbl {
    IRawElementProviderFragment_Vtbl {
        base__: IUnknown_Vtbl {
            QueryInterface: root_qi::<SLOT>,
            AddRef: root_add_ref::<SLOT>,
            Release: root_release::<SLOT>,
        },
        Navigate: root_navigate,
        GetRuntimeId: root_get_runtime_id,
        BoundingRectangle: root_bounding_rect,
        GetEmbeddedFragmentRoots: root_embedded_roots,
        SetFocus: root_set_focus,
        FragmentRoot: root_fragment_root,
    }
}

const fn root_fragment_root_vtbl<const SLOT: usize>() -> IRawElementProviderFragmentRoot_Vtbl {
    IRawElementProviderFragmentRoot_Vtbl {
        base__: IUnknown_Vtbl {
            QueryInterface: root_qi::<SLOT>,
            AddRef: root_add_ref::<SLOT>,
            Release: root_release::<SLOT>,
        },
        ElementProviderFromPoint: root_element_from_point,
        GetFocus: root_get_focus,
    }
}

static ROOT_SIMPLE_VTBL: IRawElementProviderSimple_Vtbl = root_simple_vtbl::<0>();
static ROOT_FRAGMENT_VTBL: IRawElementProviderFragment_Vtbl = root_fragment_vtbl::<1>();
static ROOT_FRAGMENT_ROOT_VTBL: IRawElementProviderFragmentRoot_Vtbl =
    root_fragment_root_vtbl::<2>();

impl RootUiaCom {
    fn alloc(shared: Rc<UiaShared>) -> *mut Self {
        Box::into_raw(Box::new(Self {
            v_simple: &ROOT_SIMPLE_VTBL,
            v_fragment: &ROOT_FRAGMENT_VTBL,
            v_root: &ROOT_FRAGMENT_ROOT_VTBL,
            ref_count: AtomicU32::new(1),
            shared,
        }))
    }

    fn new_simple(shared: Rc<UiaShared>) -> IRawElementProviderSimple {
        let ptr = Self::alloc(shared);
        unsafe { IRawElementProviderSimple::from_raw(ptr.cast()) }
    }

    unsafe fn from_slot<'a, const SLOT: usize>(this: *mut c_void) -> &'a Self {
        let base = (this as *const *const c_void).sub(SLOT) as *const Self;
        &*base
    }
}

unsafe extern "system" fn root_qi<const SLOT: usize>(
    this: *mut c_void,
    riid: *const GUID,
    ppv: *mut *mut c_void,
) -> HRESULT {
    if ppv.is_null() {
        return E_POINTER;
    }
    *ppv = std::ptr::null_mut();
    if riid.is_null() {
        return E_POINTER;
    }
    let base = (this as *const *const c_void).sub(SLOT) as *mut RootUiaCom;
    let iid = &*riid;
    let target: *mut c_void = if iid == &IUnknown::IID || iid == &IRawElementProviderSimple::IID {
        &mut (*base).v_simple as *mut _ as *mut c_void
    } else if iid == &IRawElementProviderFragment::IID {
        &mut (*base).v_fragment as *mut _ as *mut c_void
    } else if iid == &IRawElementProviderFragmentRoot::IID {
        &mut (*base).v_root as *mut _ as *mut c_void
    } else {
        return E_NOINTERFACE;
    };
    (*base).ref_count.fetch_add(1, Ordering::Relaxed);
    *ppv = target;
    S_OK
}

unsafe extern "system" fn root_add_ref<const SLOT: usize>(this: *mut c_void) -> u32 {
    let me = RootUiaCom::from_slot::<SLOT>(this);
    me.ref_count.fetch_add(1, Ordering::Relaxed) + 1
}

unsafe extern "system" fn root_release<const SLOT: usize>(this: *mut c_void) -> u32 {
    let base = (this as *const *const c_void).sub(SLOT) as *mut RootUiaCom;
    let prev = (*base).ref_count.fetch_sub(1, Ordering::Release);
    if prev == 1 {
        std::sync::atomic::fence(Ordering::Acquire);
        drop(Box::from_raw(base));
    }
    prev.saturating_sub(1)
}

unsafe extern "system" fn root_provider_options(
    _this: *mut c_void,
    pretval: *mut ProviderOptions,
) -> HRESULT {
    if pretval.is_null() {
        return E_POINTER;
    }
    *pretval =
        ProviderOptions(ProviderOptions_ServerSideProvider.0 | ProviderOptions_UseComThreading.0);
    S_OK
}

unsafe extern "system" fn root_get_pattern_provider(
    _this: *mut c_void,
    _patternid: UIA_PATTERN_ID,
    pretval: *mut *mut c_void,
) -> HRESULT {
    if !pretval.is_null() {
        *pretval = std::ptr::null_mut();
    }
    S_OK
}

#[allow(non_upper_case_globals)]
unsafe extern "system" fn root_get_property_value(
    _this: *mut c_void,
    propertyid: UIA_PROPERTY_ID,
    pretval: *mut MaybeUninit<VARIANT>,
) -> HRESULT {
    if pretval.is_null() {
        return E_POINTER;
    }
    let var = match propertyid {
        UIA_NamePropertyId => VARIANT::from("Multi-Audio"),
        UIA_ControlTypePropertyId => VARIANT::from(UIA_WindowControlTypeId.0),
        UIA_IsKeyboardFocusablePropertyId => VARIANT::from(true),
        _ => VARIANT::default(),
    };
    pretval.write(MaybeUninit::new(var));
    S_OK
}

unsafe extern "system" fn root_host_provider(
    this: *mut c_void,
    pretval: *mut *mut c_void,
) -> HRESULT {
    if pretval.is_null() {
        return E_POINTER;
    }
    *pretval = std::ptr::null_mut();
    let me = RootUiaCom::from_slot::<0>(this);
    match UiaHostProviderFromHwnd(me.shared.hwnd) {
        Ok(host) => {
            *pretval = host.into_raw();
            S_OK
        }
        Err(e) => e.code(),
    }
}

#[allow(non_upper_case_globals)]
unsafe extern "system" fn root_navigate(
    this: *mut c_void,
    direction: NavigateDirection,
    pretval: *mut *mut c_void,
) -> HRESULT {
    if pretval.is_null() {
        return E_POINTER;
    }
    *pretval = std::ptr::null_mut();
    let me = RootUiaCom::from_slot::<1>(this);
    let target_id = {
        let state = me.shared.state.borrow();
        match direction {
            NavigateDirection_FirstChild => state.controls.first().map(|c| c.id),
            NavigateDirection_LastChild => state.controls.last().map(|c| c.id),
            _ => None,
        }
    };
    if let Some(id) = target_id {
        *pretval = ControlUiaCom::alloc_fragment(Rc::clone(&me.shared), id);
    }
    S_OK
}

unsafe extern "system" fn root_get_runtime_id(
    _this: *mut c_void,
    pretval: *mut *mut SAFEARRAY,
) -> HRESULT {
    if !pretval.is_null() {
        *pretval = std::ptr::null_mut();
    }
    S_OK
}

unsafe extern "system" fn root_bounding_rect(this: *mut c_void, pretval: *mut UiaRect) -> HRESULT {
    if pretval.is_null() {
        return E_POINTER;
    }
    let me = RootUiaCom::from_slot::<1>(this);
    let mut rc = RECT::default();
    let _ = GetClientRect(me.shared.hwnd, &mut rc);
    let mut pt = POINT {
        x: rc.left,
        y: rc.top,
    };
    let _ = ClientToScreen(me.shared.hwnd, &mut pt);
    *pretval = UiaRect {
        left: pt.x as f64,
        top: pt.y as f64,
        width: (rc.right - rc.left).max(0) as f64,
        height: (rc.bottom - rc.top).max(0) as f64,
    };
    S_OK
}

unsafe extern "system" fn root_embedded_roots(
    _this: *mut c_void,
    pretval: *mut *mut SAFEARRAY,
) -> HRESULT {
    if !pretval.is_null() {
        *pretval = std::ptr::null_mut();
    }
    S_OK
}

unsafe extern "system" fn root_set_focus(_this: *mut c_void) -> HRESULT {
    S_OK
}

unsafe extern "system" fn root_fragment_root(
    this: *mut c_void,
    pretval: *mut *mut c_void,
) -> HRESULT {
    if pretval.is_null() {
        return E_POINTER;
    }
    let base = (this as *const *const c_void).sub(1) as *mut RootUiaCom;
    (*base).ref_count.fetch_add(1, Ordering::Relaxed);
    *pretval = &mut (*base).v_root as *mut _ as *mut c_void;
    S_OK
}

unsafe extern "system" fn root_element_from_point(
    this: *mut c_void,
    x: f64,
    y: f64,
    pretval: *mut *mut c_void,
) -> HRESULT {
    if pretval.is_null() {
        return E_POINTER;
    }
    *pretval = std::ptr::null_mut();
    let me = RootUiaCom::from_slot::<2>(this);
    let mut pt = POINT {
        x: x.round() as i32,
        y: y.round() as i32,
    };
    let dpi = GetDpiForWindow(me.shared.hwnd).max(96) as f32;
    let _ = ScreenToClient(me.shared.hwnd, &mut pt);
    let x_dip = (pt.x as f32) * 96.0 / dpi;
    let y_dip = (pt.y as f32) * 96.0 / dpi;

    let hit = me.shared.state.borrow().hit_test_control(x_dip, y_dip);
    if let Some(id) = hit {
        *pretval = ControlUiaCom::alloc_fragment(Rc::clone(&me.shared), id);
    }
    S_OK
}

unsafe extern "system" fn root_get_focus(this: *mut c_void, pretval: *mut *mut c_void) -> HRESULT {
    if pretval.is_null() {
        return E_POINTER;
    }
    *pretval = std::ptr::null_mut();
    let me = RootUiaCom::from_slot::<2>(this);
    let focused = me.shared.state.borrow().focused;
    if let Some(id) = focused {
        *pretval = ControlUiaCom::alloc_fragment(Rc::clone(&me.shared), id);
    }
    S_OK
}

// ============================================================================
// Control UIA COM Provider
// ============================================================================

#[repr(C)]
struct ControlUiaCom {
    v_simple: *const IRawElementProviderSimple_Vtbl,
    v_fragment: *const IRawElementProviderFragment_Vtbl,
    v_invoke: *const IInvokeProvider_Vtbl,
    v_toggle: *const IToggleProvider_Vtbl,
    v_range: *const IRangeValueProvider_Vtbl,
    ref_count: AtomicU32,
    shared: Rc<UiaShared>,
    id: ControlId,
}

const fn ctrl_simple_vtbl<const SLOT: usize>() -> IRawElementProviderSimple_Vtbl {
    IRawElementProviderSimple_Vtbl {
        base__: IUnknown_Vtbl {
            QueryInterface: ctrl_qi::<SLOT>,
            AddRef: ctrl_add_ref::<SLOT>,
            Release: ctrl_release::<SLOT>,
        },
        ProviderOptions: ctrl_provider_options,
        GetPatternProvider: ctrl_get_pattern_provider,
        GetPropertyValue: ctrl_get_property_value,
        HostRawElementProvider: ctrl_host_provider,
    }
}

const fn ctrl_fragment_vtbl<const SLOT: usize>() -> IRawElementProviderFragment_Vtbl {
    IRawElementProviderFragment_Vtbl {
        base__: IUnknown_Vtbl {
            QueryInterface: ctrl_qi::<SLOT>,
            AddRef: ctrl_add_ref::<SLOT>,
            Release: ctrl_release::<SLOT>,
        },
        Navigate: ctrl_navigate,
        GetRuntimeId: ctrl_get_runtime_id,
        BoundingRectangle: ctrl_bounding_rect,
        GetEmbeddedFragmentRoots: ctrl_embedded_roots,
        SetFocus: ctrl_set_focus,
        FragmentRoot: ctrl_fragment_root,
    }
}

const fn ctrl_invoke_vtbl<const SLOT: usize>() -> IInvokeProvider_Vtbl {
    IInvokeProvider_Vtbl {
        base__: IUnknown_Vtbl {
            QueryInterface: ctrl_qi::<SLOT>,
            AddRef: ctrl_add_ref::<SLOT>,
            Release: ctrl_release::<SLOT>,
        },
        Invoke: ctrl_invoke,
    }
}

const fn ctrl_toggle_vtbl<const SLOT: usize>() -> IToggleProvider_Vtbl {
    IToggleProvider_Vtbl {
        base__: IUnknown_Vtbl {
            QueryInterface: ctrl_qi::<SLOT>,
            AddRef: ctrl_add_ref::<SLOT>,
            Release: ctrl_release::<SLOT>,
        },
        Toggle: ctrl_toggle,
        ToggleState: ctrl_toggle_state,
    }
}

const fn ctrl_range_vtbl<const SLOT: usize>() -> IRangeValueProvider_Vtbl {
    IRangeValueProvider_Vtbl {
        base__: IUnknown_Vtbl {
            QueryInterface: ctrl_qi::<SLOT>,
            AddRef: ctrl_add_ref::<SLOT>,
            Release: ctrl_release::<SLOT>,
        },
        SetValue: ctrl_range_set_value,
        Value: ctrl_range_value,
        IsReadOnly: ctrl_range_is_read_only,
        Maximum: ctrl_range_max,
        Minimum: ctrl_range_min,
        LargeChange: ctrl_range_large,
        SmallChange: ctrl_range_small,
    }
}

static CTRL_SIMPLE_VTBL: IRawElementProviderSimple_Vtbl = ctrl_simple_vtbl::<0>();
static CTRL_FRAGMENT_VTBL: IRawElementProviderFragment_Vtbl = ctrl_fragment_vtbl::<1>();
static CTRL_INVOKE_VTBL: IInvokeProvider_Vtbl = ctrl_invoke_vtbl::<2>();
static CTRL_TOGGLE_VTBL: IToggleProvider_Vtbl = ctrl_toggle_vtbl::<3>();
static CTRL_RANGE_VTBL: IRangeValueProvider_Vtbl = ctrl_range_vtbl::<4>();

impl ControlUiaCom {
    fn alloc(shared: Rc<UiaShared>, id: ControlId) -> *mut Self {
        Box::into_raw(Box::new(Self {
            v_simple: &CTRL_SIMPLE_VTBL,
            v_fragment: &CTRL_FRAGMENT_VTBL,
            v_invoke: &CTRL_INVOKE_VTBL,
            v_toggle: &CTRL_TOGGLE_VTBL,
            v_range: &CTRL_RANGE_VTBL,
            ref_count: AtomicU32::new(1),
            shared,
            id,
        }))
    }

    fn new_simple(shared: Rc<UiaShared>, id: ControlId) -> IRawElementProviderSimple {
        let ptr = Self::alloc(shared, id);
        unsafe { IRawElementProviderSimple::from_raw(ptr.cast()) }
    }

    unsafe fn alloc_fragment(shared: Rc<UiaShared>, id: ControlId) -> *mut c_void {
        let ptr = Self::alloc(shared, id);
        &mut (*ptr).v_fragment as *mut _ as *mut c_void
    }

    unsafe fn from_slot<'a, const SLOT: usize>(this: *mut c_void) -> &'a Self {
        let base = (this as *const *const c_void).sub(SLOT) as *const Self;
        &*base
    }

    fn with_node<R>(
        &self,
        f: impl FnOnce(&crate::ui::controls::ControlNode, bool) -> R,
    ) -> Option<R> {
        let state = self.shared.state.borrow();
        let is_focused = state.focused == Some(self.id);
        state.control_by_id(self.id).map(|n| f(n, is_focused))
    }
}

unsafe extern "system" fn ctrl_qi<const SLOT: usize>(
    this: *mut c_void,
    riid: *const GUID,
    ppv: *mut *mut c_void,
) -> HRESULT {
    if ppv.is_null() {
        return E_POINTER;
    }
    *ppv = std::ptr::null_mut();
    if riid.is_null() {
        return E_POINTER;
    }
    let base = (this as *const *const c_void).sub(SLOT) as *mut ControlUiaCom;
    let iid = &*riid;
    let target: *mut c_void = if iid == &IUnknown::IID || iid == &IRawElementProviderSimple::IID {
        &mut (*base).v_simple as *mut _ as *mut c_void
    } else if iid == &IRawElementProviderFragment::IID {
        &mut (*base).v_fragment as *mut _ as *mut c_void
    } else if iid == &IInvokeProvider::IID {
        &mut (*base).v_invoke as *mut _ as *mut c_void
    } else if iid == &IToggleProvider::IID {
        &mut (*base).v_toggle as *mut _ as *mut c_void
    } else if iid == &IRangeValueProvider::IID {
        &mut (*base).v_range as *mut _ as *mut c_void
    } else {
        return E_NOINTERFACE;
    };
    (*base).ref_count.fetch_add(1, Ordering::Relaxed);
    *ppv = target;
    S_OK
}

unsafe extern "system" fn ctrl_add_ref<const SLOT: usize>(this: *mut c_void) -> u32 {
    let me = ControlUiaCom::from_slot::<SLOT>(this);
    me.ref_count.fetch_add(1, Ordering::Relaxed) + 1
}

unsafe extern "system" fn ctrl_release<const SLOT: usize>(this: *mut c_void) -> u32 {
    let base = (this as *const *const c_void).sub(SLOT) as *mut ControlUiaCom;
    let prev = (*base).ref_count.fetch_sub(1, Ordering::Release);
    if prev == 1 {
        std::sync::atomic::fence(Ordering::Acquire);
        drop(Box::from_raw(base));
    }
    prev.saturating_sub(1)
}

unsafe extern "system" fn ctrl_provider_options(
    _this: *mut c_void,
    pretval: *mut ProviderOptions,
) -> HRESULT {
    if pretval.is_null() {
        return E_POINTER;
    }
    *pretval =
        ProviderOptions(ProviderOptions_ServerSideProvider.0 | ProviderOptions_UseComThreading.0);
    S_OK
}

#[allow(non_upper_case_globals)]
unsafe extern "system" fn ctrl_get_pattern_provider(
    this: *mut c_void,
    patternid: UIA_PATTERN_ID,
    pretval: *mut *mut c_void,
) -> HRESULT {
    if pretval.is_null() {
        return E_POINTER;
    }
    *pretval = std::ptr::null_mut();
    let base = (this as *const *const c_void).sub(0) as *mut ControlUiaCom;
    let role = (*base).with_node(|n, _| n.role);
    let Some(role) = role else {
        return S_OK;
    };
    let ptr: Option<*mut c_void> = match (role, patternid) {
        (ControlRole::Button | ControlRole::Dropdown, UIA_InvokePatternId) => {
            Some(&mut (*base).v_invoke as *mut _ as *mut c_void)
        }
        (ControlRole::Checkbox, UIA_TogglePatternId) => {
            Some(&mut (*base).v_toggle as *mut _ as *mut c_void)
        }
        (ControlRole::Slider, UIA_RangeValuePatternId) => {
            Some(&mut (*base).v_range as *mut _ as *mut c_void)
        }
        _ => None,
    };
    if let Some(p) = ptr {
        (*base).ref_count.fetch_add(1, Ordering::Relaxed);
        *pretval = p;
    }
    S_OK
}

#[allow(non_upper_case_globals)]
unsafe extern "system" fn ctrl_get_property_value(
    this: *mut c_void,
    propertyid: UIA_PROPERTY_ID,
    pretval: *mut MaybeUninit<VARIANT>,
) -> HRESULT {
    if pretval.is_null() {
        return E_POINTER;
    }
    let me = ControlUiaCom::from_slot::<0>(this);
    let var = me
        .with_node(|n, is_focused| match propertyid {
            UIA_NamePropertyId => Some(VARIANT::from(n.name.as_str())),
            UIA_ControlTypePropertyId => {
                let ct = match n.role {
                    ControlRole::Button => UIA_ButtonControlTypeId.0,
                    ControlRole::Checkbox => UIA_CheckBoxControlTypeId.0,
                    ControlRole::Slider => UIA_SliderControlTypeId.0,
                    ControlRole::Dropdown => UIA_ComboBoxControlTypeId.0,
                };
                Some(VARIANT::from(ct))
            }
            UIA_IsEnabledPropertyId => Some(VARIANT::from(n.enabled)),
            UIA_IsKeyboardFocusablePropertyId => Some(VARIANT::from(n.enabled)),
            UIA_HasKeyboardFocusPropertyId => Some(VARIANT::from(is_focused)),
            _ => None,
        })
        .flatten()
        .unwrap_or_default();
    pretval.write(MaybeUninit::new(var));
    S_OK
}

unsafe extern "system" fn ctrl_host_provider(
    _this: *mut c_void,
    pretval: *mut *mut c_void,
) -> HRESULT {
    if !pretval.is_null() {
        *pretval = std::ptr::null_mut();
    }
    S_OK
}

#[allow(non_upper_case_globals)]
unsafe extern "system" fn ctrl_navigate(
    this: *mut c_void,
    direction: NavigateDirection,
    pretval: *mut *mut c_void,
) -> HRESULT {
    if pretval.is_null() {
        return E_POINTER;
    }
    *pretval = std::ptr::null_mut();
    let me = ControlUiaCom::from_slot::<1>(this);
    match direction {
        NavigateDirection_Parent => {
            let root = RootUiaCom::alloc(Rc::clone(&me.shared));
            *pretval = &mut (*root).v_fragment as *mut _ as *mut c_void;
        }
        NavigateDirection_NextSibling | NavigateDirection_PreviousSibling => {
            let next_id = {
                let state = me.shared.state.borrow();
                let pos = state.controls.iter().position(|c| c.id == me.id);
                match (pos, direction) {
                    (Some(i), NavigateDirection_NextSibling) if i + 1 < state.controls.len() => {
                        Some(state.controls[i + 1].id)
                    }
                    (Some(i), NavigateDirection_PreviousSibling) if i > 0 => {
                        Some(state.controls[i - 1].id)
                    }
                    _ => None,
                }
            };
            if let Some(id) = next_id {
                *pretval = ControlUiaCom::alloc_fragment(Rc::clone(&me.shared), id);
            }
        }
        _ => {}
    }
    S_OK
}

unsafe extern "system" fn ctrl_get_runtime_id(
    this: *mut c_void,
    pretval: *mut *mut SAFEARRAY,
) -> HRESULT {
    if pretval.is_null() {
        return E_POINTER;
    }
    let me = ControlUiaCom::from_slot::<1>(this);
    let rid = me.with_node(|n, _| n.uia_runtime_id()).unwrap_or(9999);
    *pretval = make_child_runtime_id(rid);
    S_OK
}

unsafe extern "system" fn ctrl_bounding_rect(this: *mut c_void, pretval: *mut UiaRect) -> HRESULT {
    if pretval.is_null() {
        return E_POINTER;
    }
    let me = ControlUiaCom::from_slot::<1>(this);
    let rect = me.with_node(|n, _| n.rect);
    *pretval = match rect {
        Some(r) => dip_rect_to_screen_uia(me.shared.hwnd, r),
        None => UiaRect::default(),
    };
    S_OK
}

unsafe extern "system" fn ctrl_embedded_roots(
    _this: *mut c_void,
    pretval: *mut *mut SAFEARRAY,
) -> HRESULT {
    if !pretval.is_null() {
        *pretval = std::ptr::null_mut();
    }
    S_OK
}

unsafe extern "system" fn ctrl_set_focus(this: *mut c_void) -> HRESULT {
    let me = ControlUiaCom::from_slot::<1>(this);
    me.shared.push_action(UiaAction::SetFocus(me.id));
    S_OK
}

unsafe extern "system" fn ctrl_fragment_root(
    this: *mut c_void,
    pretval: *mut *mut c_void,
) -> HRESULT {
    if pretval.is_null() {
        return E_POINTER;
    }
    let me = ControlUiaCom::from_slot::<1>(this);
    let root = RootUiaCom::alloc(Rc::clone(&me.shared));
    *pretval = &mut (*root).v_root as *mut _ as *mut c_void;
    S_OK
}

unsafe extern "system" fn ctrl_invoke(this: *mut c_void) -> HRESULT {
    let me = ControlUiaCom::from_slot::<2>(this);
    me.shared.push_action(UiaAction::Invoke(me.id));
    S_OK
}

unsafe extern "system" fn ctrl_toggle(this: *mut c_void) -> HRESULT {
    let me = ControlUiaCom::from_slot::<3>(this);
    me.shared.push_action(UiaAction::Toggle(me.id));
    S_OK
}

unsafe extern "system" fn ctrl_toggle_state(
    this: *mut c_void,
    pretval: *mut ToggleState,
) -> HRESULT {
    if pretval.is_null() {
        return E_POINTER;
    }
    let me = ControlUiaCom::from_slot::<3>(this);
    let checked = me.with_node(|n, _| n.checked).unwrap_or(false);
    *pretval = if checked {
        ToggleState_On
    } else {
        ToggleState_Off
    };
    S_OK
}

unsafe extern "system" fn ctrl_range_set_value(this: *mut c_void, val: f64) -> HRESULT {
    let me = ControlUiaCom::from_slot::<4>(this);
    me.shared.push_action(UiaAction::SetRangeValue(me.id, val));
    S_OK
}

unsafe extern "system" fn ctrl_range_value(this: *mut c_void, pretval: *mut f64) -> HRESULT {
    if pretval.is_null() {
        return E_POINTER;
    }
    let me = ControlUiaCom::from_slot::<4>(this);
    *pretval = me.with_node(|n, _| n.range_val).unwrap_or(0.0);
    S_OK
}

unsafe extern "system" fn ctrl_range_is_read_only(
    this: *mut c_void,
    pretval: *mut BOOL,
) -> HRESULT {
    if pretval.is_null() {
        return E_POINTER;
    }
    let me = ControlUiaCom::from_slot::<4>(this);
    let enabled = me.with_node(|n, _| n.enabled).unwrap_or(false);
    *pretval = BOOL::from(!enabled);
    S_OK
}

unsafe extern "system" fn ctrl_range_max(this: *mut c_void, pretval: *mut f64) -> HRESULT {
    if pretval.is_null() {
        return E_POINTER;
    }
    let me = ControlUiaCom::from_slot::<4>(this);
    *pretval = me.with_node(|n, _| n.range_max).unwrap_or(100.0);
    S_OK
}

unsafe extern "system" fn ctrl_range_min(this: *mut c_void, pretval: *mut f64) -> HRESULT {
    if pretval.is_null() {
        return E_POINTER;
    }
    let me = ControlUiaCom::from_slot::<4>(this);
    *pretval = me.with_node(|n, _| n.range_min).unwrap_or(0.0);
    S_OK
}

unsafe extern "system" fn ctrl_range_large(this: *mut c_void, pretval: *mut f64) -> HRESULT {
    if pretval.is_null() {
        return E_POINTER;
    }
    let me = ControlUiaCom::from_slot::<4>(this);
    *pretval = me.with_node(|n, _| n.range_large).unwrap_or(10.0);
    S_OK
}

unsafe extern "system" fn ctrl_range_small(this: *mut c_void, pretval: *mut f64) -> HRESULT {
    if pretval.is_null() {
        return E_POINTER;
    }
    let me = ControlUiaCom::from_slot::<4>(this);
    *pretval = me.with_node(|n, _| n.range_small).unwrap_or(1.0);
    S_OK
}
