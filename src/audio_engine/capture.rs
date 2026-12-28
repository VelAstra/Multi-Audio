use crate::audio_engine::com::{
    build_stereo_f32_48khz_format, enable_sse_ftz_daz, parse_wave_format, CoTaskMemPtr,
    ComMtaGuard, MmcssGuard, WinEvent, IID_IAGILE_OBJECT,
};
use crate::audio_engine::discovery::{create_device_enumerator, get_device_id};
use crate::core::dsp::{normalize_capture_to_stereo, CaptureSampleFormat};
use crate::core::guard::endpoint_id_hash;
use crate::core::pipeline::CaptureFanOut;
use crate::core::types::{CaptureModeStatus, SharedTelemetryTable};
use std::ffi::c_void;
use std::mem::size_of;
use std::sync::atomic::{AtomicU32, Ordering};
use std::sync::mpsc::{self, SyncSender};
use std::sync::Arc;
use std::thread::{self, JoinHandle};
use windows::core::{Error as WinError, Interface, GUID, HRESULT, PROPVARIANT};
use windows::Win32::Foundation::{
    E_NOINTERFACE, E_POINTER, S_OK, WAIT_EVENT, WAIT_OBJECT_0, WAIT_TIMEOUT,
};
use windows::Win32::Media::Audio::{
    eConsole, eRender, ActivateAudioInterfaceAsync, IActivateAudioInterfaceCompletionHandler,
    IActivateAudioInterfaceCompletionHandler_Vtbl, IAudioCaptureClient, IAudioClient,
    AUDCLNT_BUFFERFLAGS_SILENT, AUDCLNT_SHAREMODE_SHARED, AUDCLNT_STREAMFLAGS_EVENTCALLBACK,
    AUDCLNT_STREAMFLAGS_LOOPBACK, AUDIOCLIENT_ACTIVATION_PARAMS,
    AUDIOCLIENT_ACTIVATION_TYPE_PROCESS_LOOPBACK, AUDIOCLIENT_PROCESS_LOOPBACK_PARAMS,
    PROCESS_LOOPBACK_MODE_EXCLUDE_TARGET_PROCESS_TREE, VIRTUAL_AUDIO_DEVICE_PROCESS_LOOPBACK,
};
use windows::Win32::System::Com::{BLOB, CLSCTX_ALL};
use windows::Win32::System::Threading::{
    GetCurrentProcessId, WaitForMultipleObjects, WaitForSingleObject,
};
use windows::Win32::System::Variant::VT_BLOB;

const CAPTURE_STAGING_FRAMES: usize = 16_384;
const WAIT_TIMEOUT_MS: u32 = 200;

#[derive(Debug, Clone)]
pub struct CaptureStartInfo {
    pub mode: CaptureModeStatus,
    pub captured_endpoint_id: Option<String>,
    pub sample_rate_hz: u32,
}

pub enum CaptureExitReport {
    Stopped { fanout: CaptureFanOut },
    Failed { fanout: CaptureFanOut, hresult: i32 },
}

pub struct CaptureThreadHandle {
    stop_event: Arc<WinEvent>,
    join_handle: Option<JoinHandle<()>>,
}

impl CaptureThreadHandle {
    pub fn request_stop(&self) {
        self.stop_event.set();
    }

    pub fn join(mut self) {
        self.stop_event.set();
        if let Some(handle) = self.join_handle.take() {
            let _ = handle.join();
        }
    }
}

#[repr(C)]
struct ComActivationHandler {
    vtable: *const IActivateAudioInterfaceCompletionHandler_Vtbl,
    ref_count: AtomicU32,
    done_event: Arc<WinEvent>,
}

static ACTIVATION_VTBL: IActivateAudioInterfaceCompletionHandler_Vtbl =
    IActivateAudioInterfaceCompletionHandler_Vtbl {
        base__: windows::core::IUnknown_Vtbl {
            QueryInterface: activation_query_interface,
            AddRef: activation_add_ref,
            Release: activation_release,
        },
        ActivateCompleted: activation_completed,
    };

impl ComActivationHandler {
    fn into_interface(done_event: Arc<WinEvent>) -> IActivateAudioInterfaceCompletionHandler {
        let boxed = Box::new(Self {
            vtable: &ACTIVATION_VTBL,
            ref_count: AtomicU32::new(1),
            done_event,
        });
        let raw = Box::into_raw(boxed).cast::<c_void>();
        unsafe { IActivateAudioInterfaceCompletionHandler::from_raw(raw) }
    }
}

unsafe extern "system" fn activation_query_interface(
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
        || requested == IActivateAudioInterfaceCompletionHandler::IID
        || requested == IID_IAGILE_OBJECT
    {
        unsafe {
            *interface = this;
        }
        activation_add_ref(this);
        S_OK
    } else {
        unsafe {
            *interface = std::ptr::null_mut();
        }
        E_NOINTERFACE
    }
}

unsafe extern "system" fn activation_add_ref(this: *mut c_void) -> u32 {
    let obj = unsafe { &*(this.cast::<ComActivationHandler>()) };
    obj.ref_count.fetch_add(1, Ordering::Relaxed) + 1
}

unsafe extern "system" fn activation_release(this: *mut c_void) -> u32 {
    let obj = unsafe { &*(this.cast::<ComActivationHandler>()) };
    let prev = obj.ref_count.fetch_sub(1, Ordering::Release);
    if prev == 1 {
        std::sync::atomic::fence(Ordering::Acquire);
        unsafe {
            drop(Box::from_raw(this.cast::<ComActivationHandler>()));
        }
    }
    prev.saturating_sub(1)
}

unsafe extern "system" fn activation_completed(
    this: *mut c_void,
    _activateoperation: *mut c_void,
) -> HRESULT {
    let obj = unsafe { &*(this.cast::<ComActivationHandler>()) };
    obj.done_event.set();
    S_OK
}

#[repr(C)]
struct RawBlobPropVariant {
    vt: u16,
    w_reserved1: u16,
    w_reserved2: u16,
    w_reserved3: u16,
    blob: BLOB,
}

const _: () = assert!(size_of::<RawBlobPropVariant>() == size_of::<PROPVARIANT>());

struct ActivatedCapture {
    audio_client: IAudioClient,
    sample_rate_hz: u32,
    channels: u16,
    block_align: u16,
    sample_format: CaptureSampleFormat,
    mode: CaptureModeStatus,
    captured_endpoint_id: Option<String>,
}

fn try_activate_process_loopback() -> Result<ActivatedCapture, WinError> {
    let pid = unsafe { GetCurrentProcessId() };
    let mut params = AUDIOCLIENT_ACTIVATION_PARAMS {
        ActivationType: AUDIOCLIENT_ACTIVATION_TYPE_PROCESS_LOOPBACK,
        Anonymous: windows::Win32::Media::Audio::AUDIOCLIENT_ACTIVATION_PARAMS_0 {
            ProcessLoopbackParams: AUDIOCLIENT_PROCESS_LOOPBACK_PARAMS {
                TargetProcessId: pid,
                ProcessLoopbackMode: PROCESS_LOOPBACK_MODE_EXCLUDE_TARGET_PROCESS_TREE,
            },
        },
    };

    let raw_propvar = RawBlobPropVariant {
        vt: VT_BLOB.0,
        w_reserved1: 0,
        w_reserved2: 0,
        w_reserved3: 0,
        blob: BLOB {
            cbSize: size_of::<AUDIOCLIENT_ACTIVATION_PARAMS>() as u32,
            pBlobData: (&mut params as *mut AUDIOCLIENT_ACTIVATION_PARAMS).cast::<u8>(),
        },
    };

    let done_event = Arc::new(WinEvent::new(true, false)?);
    let handler = ComActivationHandler::into_interface(Arc::clone(&done_event));

    let async_op = unsafe {
        ActivateAudioInterfaceAsync(
            VIRTUAL_AUDIO_DEVICE_PROCESS_LOOPBACK,
            &IAudioClient::IID,
            Some((&raw_propvar as *const RawBlobPropVariant).cast::<PROPVARIANT>()),
            &handler,
        )?
    };

    let wait_res = unsafe { WaitForSingleObject(done_event.raw(), 3_000) };
    if wait_res != WAIT_OBJECT_0 {
        return Err(WinError::from_hresult(HRESULT(-2147467259_i32)));
    }

    let mut activate_hr = HRESULT(0);
    let mut activated_unknown = None;
    unsafe {
        async_op.GetActivateResult(&mut activate_hr, &mut activated_unknown)?;
    }
    activate_hr.ok()?;

    let unknown =
        activated_unknown.ok_or_else(|| WinError::from_hresult(HRESULT(-2147467262_i32)))?;
    let audio_client: IAudioClient = unknown.cast()?;

    // Process loopback returns E_NOTIMPL on GetMixFormat(); initialize directly with explicit 48 kHz 2ch IEEE float.
    let wfx = build_stereo_f32_48khz_format();
    unsafe {
        audio_client.Initialize(
            AUDCLNT_SHAREMODE_SHARED,
            AUDCLNT_STREAMFLAGS_LOOPBACK | AUDCLNT_STREAMFLAGS_EVENTCALLBACK,
            0,
            0,
            &wfx.Format,
            None,
        )?;
    }

    Ok(ActivatedCapture {
        audio_client,
        sample_rate_hz: 48_000,
        channels: 2,
        block_align: 8,
        sample_format: CaptureSampleFormat::F32,
        mode: CaptureModeStatus::ProcessLoopbackActive { excluded_pid: pid },
        captured_endpoint_id: None,
    })
}

fn try_activate_legacy_endpoint_loopback() -> Result<ActivatedCapture, WinError> {
    let enumerator = create_device_enumerator()?;
    let device = unsafe { enumerator.GetDefaultAudioEndpoint(eRender, eConsole)? };
    let endpoint_id = get_device_id(&device)?;
    let audio_client: IAudioClient = unsafe { device.Activate(CLSCTX_ALL, None)? };

    let raw_fmt = unsafe { audio_client.GetMixFormat()? };
    let fmt_guard = CoTaskMemPtr::from_raw(raw_fmt)
        .ok_or_else(|| WinError::from_hresult(HRESULT(-2147467261_i32)))?;
    let parsed = unsafe { parse_wave_format(fmt_guard.as_ptr()) }
        .ok_or_else(|| WinError::from_hresult(HRESULT(-2147024809_i32)))?;

    unsafe {
        audio_client.Initialize(
            AUDCLNT_SHAREMODE_SHARED,
            AUDCLNT_STREAMFLAGS_LOOPBACK | AUDCLNT_STREAMFLAGS_EVENTCALLBACK,
            0,
            0,
            fmt_guard.as_ptr(),
            None,
        )?;
    }

    let hash = endpoint_id_hash(&endpoint_id);
    Ok(ActivatedCapture {
        audio_client,
        sample_rate_hz: parsed.sample_rate_hz,
        channels: parsed.channels,
        block_align: parsed.block_align,
        sample_format: parsed.capture_format,
        mode: CaptureModeStatus::EndpointLoopbackFallback {
            captured_endpoint_hash: hash,
        },
        captured_endpoint_id: Some(endpoint_id),
    })
}

fn activate_capture_with_fallback() -> Result<ActivatedCapture, WinError> {
    match try_activate_process_loopback() {
        Ok(cap) => Ok(cap),
        Err(_) => try_activate_legacy_endpoint_loopback(),
    }
}

pub struct CaptureSpawnError {
    pub fanout: Option<CaptureFanOut>,
    pub hresult: i32,
}

/// Spawns the MTA MMCSS `"Pro Audio"` capture thread.
/// Returns `Ok((handle, init_info))` if WASAPI capture started, or `Err(Box<CaptureSpawnError>)`
/// returning `CaptureFanOut` safely back to the MTA control thread whenever available.
pub fn spawn_capture_thread(
    fanout: CaptureFanOut,
    telemetry: Arc<SharedTelemetryTable>,
    exit_tx: SyncSender<CaptureExitReport>,
    control_wake_event: Arc<WinEvent>,
) -> Result<(CaptureThreadHandle, CaptureStartInfo), Box<CaptureSpawnError>> {
    let stop_event = match WinEvent::new(true, false) {
        Ok(ev) => Arc::new(ev),
        Err(err) => {
            return Err(Box::new(CaptureSpawnError {
                fanout: Some(fanout),
                hresult: err.code().0,
            }));
        }
    };

    let (fanout_tx, fanout_rx) = mpsc::sync_channel::<CaptureFanOut>(1);
    let (init_tx, init_rx) =
        mpsc::sync_channel::<Result<CaptureStartInfo, (CaptureFanOut, i32)>>(1);

    let stop_clone = Arc::clone(&stop_event);
    let spawn_res = thread::Builder::new()
        .name("multi-audio-capture".to_string())
        .spawn(move || {
            let Ok(fanout) = fanout_rx.recv() else {
                return;
            };
            capture_thread_main(
                fanout,
                telemetry,
                stop_clone,
                init_tx,
                exit_tx,
                control_wake_event,
            );
        });

    let join_handle = match spawn_res {
        Ok(h) => h,
        Err(_) => {
            return Err(Box::new(CaptureSpawnError {
                fanout: Some(fanout),
                hresult: -2147467259_i32,
            }));
        }
    };
    let _ = fanout_tx.send(fanout);

    match init_rx.recv() {
        Ok(Ok(info)) => Ok((
            CaptureThreadHandle {
                stop_event,
                join_handle: Some(join_handle),
            },
            info,
        )),
        Ok(Err((returned_fanout, hresult))) => {
            let _ = join_handle.join();
            Err(Box::new(CaptureSpawnError {
                fanout: Some(returned_fanout),
                hresult,
            }))
        }
        Err(_) => {
            let _ = join_handle.join();
            Err(Box::new(CaptureSpawnError {
                fanout: None,
                hresult: -2147467259_i32,
            }))
        }
    }
}

fn capture_thread_main(
    mut fanout: CaptureFanOut,
    telemetry: Arc<SharedTelemetryTable>,
    stop_event: Arc<WinEvent>,
    init_tx: SyncSender<Result<CaptureStartInfo, (CaptureFanOut, i32)>>,
    exit_tx: SyncSender<CaptureExitReport>,
    control_wake_event: Arc<WinEvent>,
) {
    let _com = match ComMtaGuard::init() {
        Ok(g) => g,
        Err(err) => {
            let _ = init_tx.send(Err((fanout, err.code().0)));
            return;
        }
    };
    enable_sse_ftz_daz();
    let _mmcss = MmcssGuard::enter_pro_audio();

    let activated = match activate_capture_with_fallback() {
        Ok(c) => c,
        Err(err) => {
            let _ = init_tx.send(Err((fanout, err.code().0)));
            return;
        }
    };

    let audio_event = match WinEvent::new(false, false) {
        Ok(ev) => ev,
        Err(err) => {
            let _ = init_tx.send(Err((fanout, err.code().0)));
            return;
        }
    };

    if let Err(err) = unsafe { activated.audio_client.SetEventHandle(audio_event.raw()) } {
        let _ = init_tx.send(Err((fanout, err.code().0)));
        return;
    }

    let capture_client: IAudioCaptureClient = match unsafe { activated.audio_client.GetService() } {
        Ok(c) => c,
        Err(err) => {
            let _ = init_tx.send(Err((fanout, err.code().0)));
            return;
        }
    };

    // Pre-allocate stereo staging buffer once before starting real-time capture loop.
    let mut staging_stereo = vec![[0.0_f32; 2]; CAPTURE_STAGING_FRAMES];

    if let Err(err) = unsafe { activated.audio_client.Start() } {
        let _ = init_tx.send(Err((fanout, err.code().0)));
        return;
    }

    let info = CaptureStartInfo {
        mode: activated.mode,
        captured_endpoint_id: activated.captured_endpoint_id.clone(),
        sample_rate_hz: activated.sample_rate_hz,
    };
    let _ = init_tx.send(Ok(info));

    // Real-time loop: zero allocations, zero locks, zero panics.
    let handles = [audio_event.raw(), stop_event.raw()];
    let mut fault_hr: Option<i32> = None;

    loop {
        let wait = unsafe { WaitForMultipleObjects(&handles, false, WAIT_TIMEOUT_MS) };
        if wait == WAIT_EVENT(WAIT_OBJECT_0.0 + 1) {
            break;
        }
        if wait == WAIT_TIMEOUT {
            // Drain pending AddSink / RetireSink commands and decay master meters during silence.
            fanout.process_capture_quantum(&[], true, &telemetry.master, &telemetry.slots);
        }

        loop {
            let packet_frames = match unsafe { capture_client.GetNextPacketSize() } {
                Ok(n) => n,
                Err(err) => {
                    fault_hr = Some(err.code().0);
                    break;
                }
            };
            if packet_frames == 0 {
                break;
            }

            let mut data_ptr: *mut u8 = std::ptr::null_mut();
            let mut num_frames: u32 = 0;
            let mut flags: u32 = 0;

            if let Err(err) = unsafe {
                capture_client.GetBuffer(&mut data_ptr, &mut num_frames, &mut flags, None, None)
            } {
                fault_hr = Some(err.code().0);
                break;
            }

            let total_frames = num_frames as usize;
            let is_silent =
                (flags & (AUDCLNT_BUFFERFLAGS_SILENT.0 as u32)) != 0 || data_ptr.is_null();

            if total_frames > 0 {
                if is_silent {
                    let mut remaining = total_frames;
                    while remaining > 0 {
                        let chunk = remaining.min(staging_stereo.len());
                        if let Some(slice) = staging_stereo.get(..chunk) {
                            fanout.process_capture_quantum(
                                slice,
                                true,
                                &telemetry.master,
                                &telemetry.slots,
                            );
                        }
                        remaining -= chunk;
                    }
                } else {
                    let bytes_per_frame = usize::from(activated.block_align);
                    let src_channels = usize::from(activated.channels);
                    if let Some(total_bytes) = total_frames.checked_mul(bytes_per_frame) {
                        let raw_bytes =
                            unsafe { std::slice::from_raw_parts(data_ptr, total_bytes) };
                        let mut frame_off = 0usize;
                        while frame_off < total_frames {
                            let chunk_frames = (total_frames - frame_off).min(staging_stereo.len());
                            let byte_start = frame_off * bytes_per_frame;
                            let byte_end = byte_start + chunk_frames * bytes_per_frame;
                            if let (Some(in_bytes), Some(out_slice)) = (
                                raw_bytes.get(byte_start..byte_end),
                                staging_stereo.get_mut(..chunk_frames),
                            ) {
                                let written = normalize_capture_to_stereo(
                                    in_bytes,
                                    activated.sample_format,
                                    src_channels,
                                    out_slice,
                                );
                                if let Some(valid_out) = out_slice.get(..written) {
                                    fanout.process_capture_quantum(
                                        valid_out,
                                        false,
                                        &telemetry.master,
                                        &telemetry.slots,
                                    );
                                }
                            }
                            frame_off += chunk_frames;
                        }
                    }
                }
            }

            if let Err(err) = unsafe { capture_client.ReleaseBuffer(num_frames) } {
                fault_hr = Some(err.code().0);
                break;
            }
        }

        if fault_hr.is_some() {
            break;
        }
    }

    unsafe {
        let _ = activated.audio_client.Stop();
    }

    let report = match fault_hr {
        Some(hresult) => CaptureExitReport::Failed { fanout, hresult },
        None => CaptureExitReport::Stopped { fanout },
    };
    let _ = exit_tx.send(report);
    control_wake_event.set();
}
