use crate::audio_engine::com::{pwstr_slice_to_string, WinEvent, IID_IAGILE_OBJECT};
use std::ffi::c_void;
use std::sync::atomic::{AtomicU32, Ordering};
use std::sync::mpsc::SyncSender;
use std::sync::Arc;
use windows::core::{Error as WinError, Interface, GUID, HRESULT, PCWSTR};
use windows::Win32::Foundation::{E_NOINTERFACE, E_POINTER, S_OK};
use windows::Win32::Media::Audio::{
    EDataFlow, ERole, IMMDeviceEnumerator, IMMNotificationClient, IMMNotificationClient_Vtbl,
    DEVICE_STATE,
};
use windows::Win32::UI::Shell::PropertiesSystem::PROPERTYKEY;

#[derive(Debug, Clone)]
pub enum HotPlugEvent {
    DeviceStateChanged {
        endpoint_id: String,
        new_state: u32,
    },
    DeviceAdded {
        endpoint_id: String,
    },
    DeviceRemoved {
        endpoint_id: String,
    },
    DefaultDeviceChanged {
        flow: EDataFlow,
        role: ERole,
        default_endpoint_id: Option<String>,
    },
    PropertyValueChanged {
        endpoint_id: String,
    },
}

#[repr(C)]
struct ComNotificationClient {
    vtable: *const IMMNotificationClient_Vtbl,
    ref_count: AtomicU32,
    tx: SyncSender<HotPlugEvent>,
    wake_event: Arc<WinEvent>,
}

static NOTIFICATION_VTBL: IMMNotificationClient_Vtbl = IMMNotificationClient_Vtbl {
    base__: windows::core::IUnknown_Vtbl {
        QueryInterface: com_query_interface,
        AddRef: com_add_ref,
        Release: com_release,
    },
    OnDeviceStateChanged: on_device_state_changed,
    OnDeviceAdded: on_device_added,
    OnDeviceRemoved: on_device_removed,
    OnDefaultDeviceChanged: on_default_device_changed,
    OnPropertyValueChanged: on_property_value_changed,
};

impl ComNotificationClient {
    fn into_interface(
        tx: SyncSender<HotPlugEvent>,
        wake_event: Arc<WinEvent>,
    ) -> IMMNotificationClient {
        let boxed = Box::new(Self {
            vtable: &NOTIFICATION_VTBL,
            ref_count: AtomicU32::new(1),
            tx,
            wake_event,
        });
        let raw = Box::into_raw(boxed).cast::<c_void>();
        unsafe { IMMNotificationClient::from_raw(raw) }
    }

    #[inline]
    fn emit(&self, ev: HotPlugEvent) {
        let _ = self.tx.try_send(ev);
        self.wake_event.set();
    }
}

unsafe extern "system" fn com_query_interface(
    this: *mut c_void,
    iid: *const GUID,
    interface: *mut *mut c_void,
) -> HRESULT {
    if interface.is_null() {
        return E_POINTER;
    }
    if iid.is_null() {
        unsafe { *interface = std::ptr::null_mut() };
        return E_POINTER;
    }
    let requested = unsafe { *iid };
    if requested == windows::core::IUnknown::IID
        || requested == IMMNotificationClient::IID
        || requested == IID_IAGILE_OBJECT
    {
        unsafe {
            *interface = this;
        }
        com_add_ref(this);
        S_OK
    } else {
        unsafe {
            *interface = std::ptr::null_mut();
        }
        E_NOINTERFACE
    }
}

unsafe extern "system" fn com_add_ref(this: *mut c_void) -> u32 {
    let client = unsafe { &*(this.cast::<ComNotificationClient>()) };
    client.ref_count.fetch_add(1, Ordering::Relaxed) + 1
}

unsafe extern "system" fn com_release(this: *mut c_void) -> u32 {
    let client = unsafe { &*(this.cast::<ComNotificationClient>()) };
    let prev = client.ref_count.fetch_sub(1, Ordering::Release);
    if prev == 1 {
        std::sync::atomic::fence(Ordering::Acquire);
        unsafe {
            drop(Box::from_raw(this.cast::<ComNotificationClient>()));
        }
    }
    prev.saturating_sub(1)
}

unsafe extern "system" fn on_device_state_changed(
    this: *mut c_void,
    pwstrdeviceid: PCWSTR,
    dwnewstate: DEVICE_STATE,
) -> HRESULT {
    let client = unsafe { &*(this.cast::<ComNotificationClient>()) };
    let endpoint_id = unsafe { pwstr_slice_to_string(pwstrdeviceid) };
    if !endpoint_id.is_empty() {
        client.emit(HotPlugEvent::DeviceStateChanged {
            endpoint_id,
            new_state: dwnewstate.0,
        });
    }
    S_OK
}

unsafe extern "system" fn on_device_added(this: *mut c_void, pwstrdeviceid: PCWSTR) -> HRESULT {
    let client = unsafe { &*(this.cast::<ComNotificationClient>()) };
    let endpoint_id = unsafe { pwstr_slice_to_string(pwstrdeviceid) };
    if !endpoint_id.is_empty() {
        client.emit(HotPlugEvent::DeviceAdded { endpoint_id });
    }
    S_OK
}

unsafe extern "system" fn on_device_removed(this: *mut c_void, pwstrdeviceid: PCWSTR) -> HRESULT {
    let client = unsafe { &*(this.cast::<ComNotificationClient>()) };
    let endpoint_id = unsafe { pwstr_slice_to_string(pwstrdeviceid) };
    if !endpoint_id.is_empty() {
        client.emit(HotPlugEvent::DeviceRemoved { endpoint_id });
    }
    S_OK
}

unsafe extern "system" fn on_default_device_changed(
    this: *mut c_void,
    flow: EDataFlow,
    role: ERole,
    pwstrdefaultdeviceid: PCWSTR,
) -> HRESULT {
    let client = unsafe { &*(this.cast::<ComNotificationClient>()) };
    let id = unsafe { pwstr_slice_to_string(pwstrdefaultdeviceid) };
    let default_endpoint_id = if id.is_empty() { None } else { Some(id) };
    client.emit(HotPlugEvent::DefaultDeviceChanged {
        flow,
        role,
        default_endpoint_id,
    });
    S_OK
}

unsafe extern "system" fn on_property_value_changed(
    this: *mut c_void,
    pwstrdeviceid: PCWSTR,
    _key: PROPERTYKEY,
) -> HRESULT {
    let client = unsafe { &*(this.cast::<ComNotificationClient>()) };
    let endpoint_id = unsafe { pwstr_slice_to_string(pwstrdeviceid) };
    if !endpoint_id.is_empty() {
        client.emit(HotPlugEvent::PropertyValueChanged { endpoint_id });
    }
    S_OK
}

/// RAII registration of `IMMNotificationClient` on an MTA `IMMDeviceEnumerator`.
pub struct HotPlugRegistration {
    enumerator: IMMDeviceEnumerator,
    client: IMMNotificationClient,
}

impl HotPlugRegistration {
    pub fn register(
        enumerator: IMMDeviceEnumerator,
        tx: SyncSender<HotPlugEvent>,
        wake_event: Arc<WinEvent>,
    ) -> Result<Self, WinError> {
        let client = ComNotificationClient::into_interface(tx, wake_event);
        unsafe {
            enumerator.RegisterEndpointNotificationCallback(&client)?;
        }
        Ok(Self { enumerator, client })
    }
}

impl Drop for HotPlugRegistration {
    fn drop(&mut self) {
        unsafe {
            let _ = self
                .enumerator
                .UnregisterEndpointNotificationCallback(&self.client);
        }
    }
}
