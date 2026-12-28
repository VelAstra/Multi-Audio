use crate::audio_engine::com::{
    enable_sse_ftz_daz, parse_wave_format, CoTaskMemPtr, ComMtaGuard, MmcssGuard,
    OutputSampleFormat, WinEvent,
};
use crate::audio_engine::discovery::{create_device_enumerator, get_device_by_id};
use crate::core::dsp::sanitize_sample;
use crate::core::pipeline::SinkDspProcessor;
use crate::core::types::{DeviceTransportKind, SharedTelemetryTable, SinkRuntimeState};
use std::sync::mpsc::SyncSender;
use std::sync::Arc;
use std::thread::{self, JoinHandle};
use windows::core::{Error as WinError, HRESULT};
use windows::Win32::Foundation::{WAIT_OBJECT_0, WAIT_TIMEOUT};
use windows::Win32::Media::Audio::{
    IAudioClient, IAudioRenderClient, AUDCLNT_BUFFERFLAGS_SILENT, AUDCLNT_E_DEVICE_INVALIDATED,
    AUDCLNT_E_ENDPOINT_CREATE_FAILED, AUDCLNT_E_SERVICE_NOT_RUNNING, AUDCLNT_SHAREMODE_SHARED,
    AUDCLNT_STREAMFLAGS_EVENTCALLBACK,
};
use windows::Win32::System::Com::CLSCTX_ALL;
use windows::Win32::System::Threading::WaitForMultipleObjects;

const RENDER_WAIT_TIMEOUT_MS: u32 = 200;

#[derive(Debug, Clone)]
pub struct RenderExitReport {
    pub slot_id: u32,
    pub endpoint_id: String,
    pub telemetry_slot: usize,
    pub reason: RenderExitReason,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum RenderExitReason {
    StoppedByControl,
    DeviceInvalidated { hresult: i32 },
    FatalError { hresult: i32 },
}

pub struct RenderThreadHandle {
    stop_event: Arc<WinEvent>,
    join_handle: Option<JoinHandle<()>>,
}

impl RenderThreadHandle {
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

pub struct RenderThreadLaunch {
    pub slot_id: u32,
    pub telemetry_slot: usize,
    pub endpoint_id: String,
    pub transport: DeviceTransportKind,
    pub src_sample_rate_hz: u32,
    pub target_fill_frames: usize,
    pub initially_muted: bool,
    pub consumer: rtrb::Consumer<[f32; 2]>,
    pub telemetry: Arc<SharedTelemetryTable>,
    pub exit_tx: SyncSender<RenderExitReport>,
    pub control_wake_event: Arc<WinEvent>,
}

pub fn spawn_render_thread(launch: RenderThreadLaunch) -> Result<RenderThreadHandle, WinError> {
    let stop_event = Arc::new(WinEvent::new(true, false)?);
    let stop_clone = Arc::clone(&stop_event);
    let thread_name = format!("multi-audio-sink-{}", launch.telemetry_slot);

    let join_handle = thread::Builder::new()
        .name(thread_name)
        .spawn(move || {
            render_thread_main(launch, stop_clone);
        })
        .map_err(|_| WinError::from_hresult(HRESULT(-2147467259_i32)))?;

    Ok(RenderThreadHandle {
        stop_event,
        join_handle: Some(join_handle),
    })
}

fn render_thread_main(mut launch: RenderThreadLaunch, stop_event: Arc<WinEvent>) {
    let exit_reason;

    'outer: {
        let _com = match ComMtaGuard::init() {
            Ok(g) => g,
            Err(err) => {
                exit_reason = RenderExitReason::FatalError {
                    hresult: err.code().0,
                };
                break 'outer;
            }
        };
        enable_sse_ftz_daz();
        let _mmcss = MmcssGuard::enter_pro_audio();

        let enumerator = match create_device_enumerator() {
            Ok(e) => e,
            Err(err) => {
                exit_reason = RenderExitReason::FatalError {
                    hresult: err.code().0,
                };
                break 'outer;
            }
        };

        let device = match get_device_by_id(&enumerator, &launch.endpoint_id) {
            Ok(d) => d,
            Err(err) => {
                exit_reason = classify_hresult(err.code().0);
                break 'outer;
            }
        };

        let audio_client: IAudioClient = match unsafe { device.Activate(CLSCTX_ALL, None) } {
            Ok(c) => c,
            Err(err) => {
                exit_reason = classify_hresult(err.code().0);
                break 'outer;
            }
        };

        let raw_fmt = match unsafe { audio_client.GetMixFormat() } {
            Ok(p) => p,
            Err(err) => {
                exit_reason = classify_hresult(err.code().0);
                break 'outer;
            }
        };

        let Some(fmt_guard) = CoTaskMemPtr::from_raw(raw_fmt) else {
            exit_reason = RenderExitReason::FatalError {
                hresult: -2147467261_i32,
            };
            break 'outer;
        };

        let Some(parsed) = (unsafe { parse_wave_format(fmt_guard.as_ptr()) }) else {
            exit_reason = RenderExitReason::FatalError {
                hresult: -2147024809_i32,
            };
            break 'outer;
        };

        // Shared-mode event-driven universal baseline (never require IAudioClient3).
        if let Err(err) = unsafe {
            audio_client.Initialize(
                AUDCLNT_SHAREMODE_SHARED,
                AUDCLNT_STREAMFLAGS_EVENTCALLBACK,
                0,
                0,
                fmt_guard.as_ptr(),
                None,
            )
        } {
            exit_reason = classify_hresult(err.code().0);
            break 'outer;
        }
        drop(fmt_guard);

        let buffer_frames = match unsafe { audio_client.GetBufferSize() } {
            Ok(n) if n > 0 => n as usize,
            Ok(_) => {
                exit_reason = RenderExitReason::FatalError {
                    hresult: -2147467259_i32,
                };
                break 'outer;
            }
            Err(err) => {
                exit_reason = classify_hresult(err.code().0);
                break 'outer;
            }
        };

        let audio_event = match WinEvent::new(false, false) {
            Ok(ev) => ev,
            Err(err) => {
                exit_reason = RenderExitReason::FatalError {
                    hresult: err.code().0,
                };
                break 'outer;
            }
        };

        if let Err(err) = unsafe { audio_client.SetEventHandle(audio_event.raw()) } {
            exit_reason = classify_hresult(err.code().0);
            break 'outer;
        }

        let render_client: IAudioRenderClient = match unsafe { audio_client.GetService() } {
            Ok(r) => r,
            Err(err) => {
                exit_reason = classify_hresult(err.code().0);
                break 'outer;
            }
        };

        let dst_channels = usize::from(parsed.channels);
        let scratch_len = buffer_frames.saturating_mul(dst_channels);
        let mut f32_scratch = vec![0.0_f32; scratch_len];
        let mut dsp = SinkDspProcessor::new(
            launch.src_sample_rate_hz,
            parsed.sample_rate_hz,
            launch.target_fill_frames,
        );

        // Pre-fill initial silent buffer so shared-mode event pump starts cleanly without glitch.
        if let Ok(init_ptr) = unsafe { render_client.GetBuffer(buffer_frames as u32) } {
            let _ = unsafe {
                render_client
                    .ReleaseBuffer(buffer_frames as u32, AUDCLNT_BUFFERFLAGS_SILENT.0 as u32)
            };
            let _ = init_ptr;
        }

        if let Err(err) = unsafe { audio_client.Start() } {
            exit_reason = classify_hresult(err.code().0);
            break 'outer;
        }

        let active_state = if launch.initially_muted {
            SinkRuntimeState::Muted
        } else if launch.transport == DeviceTransportKind::BluetoothHfp {
            SinkRuntimeState::HfpQualityWarning
        } else {
            SinkRuntimeState::ActiveStreaming
        };
        if let Some(telem) = launch.telemetry.slots.get(launch.telemetry_slot) {
            telem.set_state(active_state);
        }

        let handles = [audio_event.raw(), stop_event.raw()];
        let sink_telem = &launch.telemetry.slots[launch.telemetry_slot];
        let master_telem = &launch.telemetry.master;

        // Real-time render loop: zero allocations, zero locks, zero panics.
        loop {
            let wait = unsafe { WaitForMultipleObjects(&handles, false, RENDER_WAIT_TIMEOUT_MS) };
            if wait == windows::Win32::Foundation::WAIT_EVENT(WAIT_OBJECT_0.0 + 1) {
                exit_reason = RenderExitReason::StoppedByControl;
                break;
            }
            if wait != WAIT_OBJECT_0 && wait != WAIT_TIMEOUT {
                exit_reason = RenderExitReason::FatalError {
                    hresult: -2147467259_i32,
                };
                break;
            }

            let padding = match unsafe { audio_client.GetCurrentPadding() } {
                Ok(p) => p as usize,
                Err(err) => {
                    exit_reason = classify_hresult(err.code().0);
                    break;
                }
            };

            let frames_available = buffer_frames.saturating_sub(padding);
            if frames_available == 0 {
                continue;
            }

            let frames_to_write = frames_available.min(buffer_frames);
            let sample_count = frames_to_write.saturating_mul(dst_channels);
            if sample_count == 0 || sample_count > f32_scratch.len() {
                continue;
            }

            let out_ptr = match unsafe { render_client.GetBuffer(frames_to_write as u32) } {
                Ok(p) => p,
                Err(err) => {
                    exit_reason = classify_hresult(err.code().0);
                    break;
                }
            };

            if out_ptr.is_null() {
                let _ = unsafe {
                    render_client
                        .ReleaseBuffer(frames_to_write as u32, AUDCLNT_BUFFERFLAGS_SILENT.0 as u32)
                };
                continue;
            }

            let silent = dsp.process_render_quantum(
                &mut launch.consumer,
                frames_to_write,
                dst_channels,
                &mut f32_scratch[..sample_count],
                sink_telem,
                master_telem,
            );

            if silent {
                if let Err(err) = unsafe {
                    render_client
                        .ReleaseBuffer(frames_to_write as u32, AUDCLNT_BUFFERFLAGS_SILENT.0 as u32)
                } {
                    exit_reason = classify_hresult(err.code().0);
                    break;
                }
            } else {
                unsafe {
                    write_samples_to_wasapi_buffer(
                        &f32_scratch[..sample_count],
                        out_ptr,
                        parsed.output_format,
                    );
                }
                if let Err(err) = unsafe { render_client.ReleaseBuffer(frames_to_write as u32, 0) }
                {
                    exit_reason = classify_hresult(err.code().0);
                    break;
                }
            }
        }

        unsafe {
            let _ = audio_client.Stop();
        }
    }

    let _ = launch.exit_tx.send(RenderExitReport {
        slot_id: launch.slot_id,
        endpoint_id: launch.endpoint_id,
        telemetry_slot: launch.telemetry_slot,
        reason: exit_reason,
    });
    launch.control_wake_event.set();
}

#[inline]
fn classify_hresult(hr: i32) -> RenderExitReason {
    if hr == AUDCLNT_E_DEVICE_INVALIDATED.0
        || hr == AUDCLNT_E_SERVICE_NOT_RUNNING.0
        || hr == AUDCLNT_E_ENDPOINT_CREATE_FAILED.0
    {
        RenderExitReason::DeviceInvalidated { hresult: hr }
    } else {
        RenderExitReason::FatalError { hresult: hr }
    }
}

/// Zero-allocation sample conversion from sanitized `f32` `[-1.0, 1.0]` to WASAPI mix format.
///
/// # Safety
/// `out_ptr` must be valid for writing `samples.len()` samples of `fmt`.
#[inline]
unsafe fn write_samples_to_wasapi_buffer(
    samples: &[f32],
    out_ptr: *mut u8,
    fmt: OutputSampleFormat,
) {
    match fmt {
        OutputSampleFormat::F32 => {
            let dst =
                unsafe { std::slice::from_raw_parts_mut(out_ptr.cast::<f32>(), samples.len()) };
            for (d, &s) in dst.iter_mut().zip(samples.iter()) {
                *d = sanitize_sample(s).clamp(-1.0, 1.0);
            }
        }
        OutputSampleFormat::I16 => {
            let dst =
                unsafe { std::slice::from_raw_parts_mut(out_ptr.cast::<i16>(), samples.len()) };
            for (d, &s) in dst.iter_mut().zip(samples.iter()) {
                let c = sanitize_sample(s).clamp(-1.0, 1.0);
                *d = (c * 32767.0_f32).round().clamp(-32768.0, 32767.0) as i16;
            }
        }
        OutputSampleFormat::I24Packed => {
            let dst = unsafe { std::slice::from_raw_parts_mut(out_ptr, samples.len() * 3) };
            for (i, &s) in samples.iter().enumerate() {
                let c = f64::from(sanitize_sample(s).clamp(-1.0, 1.0));
                let q = (c * 8_388_607.0_f64)
                    .round()
                    .clamp(-8_388_608.0_f64, 8_388_607.0_f64) as i32;
                let bytes = q.to_le_bytes();
                let base = i * 3;
                if let Some(chunk) = dst.get_mut(base..base + 3) {
                    chunk[0] = bytes[0];
                    chunk[1] = bytes[1];
                    chunk[2] = bytes[2];
                }
            }
        }
        OutputSampleFormat::I24In32 | OutputSampleFormat::I32 => {
            let dst =
                unsafe { std::slice::from_raw_parts_mut(out_ptr.cast::<i32>(), samples.len()) };
            for (d, &s) in dst.iter_mut().zip(samples.iter()) {
                let c = f64::from(sanitize_sample(s).clamp(-1.0, 1.0));
                *d = (c * 2_147_483_647.0_f64)
                    .round()
                    .clamp(-2_147_483_648.0_f64, 2_147_483_647.0_f64) as i32;
            }
        }
    }
}
