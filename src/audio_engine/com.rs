use crate::core::dsp::CaptureSampleFormat;
use std::ffi::c_void;
use std::mem::size_of;
use windows::core::{w, Error as WinError, GUID, PCWSTR, PWSTR};
use windows::Win32::Foundation::{CloseHandle, HANDLE, S_FALSE, S_OK};
use windows::Win32::Media::Audio::{WAVEFORMATEX, WAVEFORMATEXTENSIBLE, WAVE_FORMAT_PCM};
use windows::Win32::Media::KernelStreaming::{KSDATAFORMAT_SUBTYPE_PCM, WAVE_FORMAT_EXTENSIBLE};
use windows::Win32::Media::Multimedia::WAVE_FORMAT_IEEE_FLOAT;
use windows::Win32::System::Com::{
    CoInitializeEx, CoTaskMemFree, CoUninitialize, COINIT_MULTITHREADED,
};
use windows::Win32::System::Threading::{
    AvRevertMmThreadCharacteristics, AvSetMmThreadCharacteristicsW, CreateEventW, ResetEvent,
    SetEvent,
};

/// `KSDATAFORMAT_SUBTYPE_IEEE_FLOAT` (`00000003-0000-0010-8000-00aa00389b71`).
pub const SUBTYPE_IEEE_FLOAT: GUID = GUID::from_u128(0x00000003_0000_0010_8000_00aa00389b71);

/// Standard stereo speaker mask (`SPEAKER_FRONT_LEFT | SPEAKER_FRONT_RIGHT`).
const SPEAKER_STEREO_MASK: u32 = 0x0000_0001 | 0x0000_0002;

/// `IAgileObject` IID (`94ea2b94-e9cc-49e0-c0ff-ee64ca8f5b90`).
pub const IID_IAGILE_OBJECT: GUID = GUID::from_u128(0x94ea2b94_e9cc_49e0_c0ff_ee64ca8f5b90);

/// RAII guard ensuring `COINIT_MULTITHREADED` COM initialization and balanced `CoUninitialize`.
pub struct ComMtaGuard {
    should_uninitialize: bool,
}

impl ComMtaGuard {
    pub fn init() -> Result<Self, WinError> {
        let hr = unsafe { CoInitializeEx(None, COINIT_MULTITHREADED) };
        if hr == S_OK || hr == S_FALSE {
            Ok(Self {
                should_uninitialize: true,
            })
        } else {
            Err(WinError::from_hresult(hr))
        }
    }
}

impl Drop for ComMtaGuard {
    fn drop(&mut self) {
        if self.should_uninitialize {
            unsafe {
                CoUninitialize();
            }
        }
    }
}

/// RAII guard for MMCSS `"Pro Audio"` thread priority scheduling.
pub struct MmcssGuard {
    handle: HANDLE,
}

impl MmcssGuard {
    pub fn enter_pro_audio() -> Option<Self> {
        let mut task_index = 0_u32;
        let handle =
            unsafe { AvSetMmThreadCharacteristicsW(w!("Pro Audio"), &mut task_index) }.ok()?;
        if handle.is_invalid() {
            None
        } else {
            Some(Self { handle })
        }
    }
}

impl Drop for MmcssGuard {
    fn drop(&mut self) {
        if !self.handle.is_invalid() {
            unsafe {
                let _ = AvRevertMmThreadCharacteristics(self.handle);
            }
        }
    }
}

/// Enables SSE Flush-To-Zero (FTZ, bit 15 = 0x8000) and Denormals-Are-Zero (DAZ, bit 6 = 0x0040)
/// on the current audio thread's MXCSR control/status register.
#[inline]
pub fn enable_sse_ftz_daz() {
    #[cfg(target_arch = "x86_64")]
    unsafe {
        let mut mxcsr: u32 = 0;
        std::arch::asm!("stmxcsr [{}]", in(reg) &mut mxcsr, options(nostack, preserves_flags));
        mxcsr |= 0x8000 | 0x0040;
        std::arch::asm!("ldmxcsr [{}]", in(reg) &mxcsr, options(nostack, preserves_flags));
    }
    #[cfg(target_arch = "x86")]
    unsafe {
        let mut mxcsr: u32 = 0;
        std::arch::asm!("stmxcsr [{}]", in(reg) &mut mxcsr, options(nostack, preserves_flags));
        mxcsr |= 0x8000 | 0x0040;
        std::arch::asm!("ldmxcsr [{}]", in(reg) &mxcsr, options(nostack, preserves_flags));
    }
}

/// RAII Win32 manual-reset or auto-reset event handle.
pub struct WinEvent {
    handle: HANDLE,
}

unsafe impl Send for WinEvent {}
unsafe impl Sync for WinEvent {}

impl WinEvent {
    pub fn new(manual_reset: bool, initial_state: bool) -> Result<Self, WinError> {
        let handle = unsafe { CreateEventW(None, manual_reset, initial_state, None)? };
        Ok(Self { handle })
    }

    #[inline]
    pub fn raw(&self) -> HANDLE {
        self.handle
    }

    #[inline]
    pub fn set(&self) {
        unsafe {
            let _ = SetEvent(self.handle);
        }
    }

    #[inline]
    pub fn reset(&self) {
        unsafe {
            let _ = ResetEvent(self.handle);
        }
    }
}

impl Drop for WinEvent {
    fn drop(&mut self) {
        if !self.handle.is_invalid() {
            unsafe {
                let _ = CloseHandle(self.handle);
            }
        }
    }
}

/// RAII wrapper for COM `CoTaskMemAlloc`-allocated pointers (e.g., `WAVEFORMATEX`, `PWSTR`).
pub struct CoTaskMemPtr<T> {
    ptr: *mut T,
}

impl<T> CoTaskMemPtr<T> {
    #[inline]
    pub fn from_raw(ptr: *mut T) -> Option<Self> {
        if ptr.is_null() {
            None
        } else {
            Some(Self { ptr })
        }
    }

    #[inline]
    pub fn as_ptr(&self) -> *const T {
        self.ptr
    }
}

impl<T> Drop for CoTaskMemPtr<T> {
    fn drop(&mut self) {
        if !self.ptr.is_null() {
            unsafe {
                CoTaskMemFree(Some(self.ptr as *const c_void));
            }
            self.ptr = std::ptr::null_mut();
        }
    }
}

/// Converts a COM-allocated `PWSTR` into a Rust `String` and frees it via `CoTaskMemFree`.
///
/// # Safety
/// `pwstr` must be null or point to a valid `CoTaskMemAlloc`-allocated null-terminated UTF-16 string.
pub unsafe fn pwstr_into_string(pwstr: PWSTR) -> String {
    if pwstr.is_null() {
        return String::new();
    }
    let _guard = CoTaskMemPtr::from_raw(pwstr.0);
    unsafe { pwstr_slice_to_string(PCWSTR(pwstr.0)) }
}

/// Reads a null-terminated `PCWSTR` into a Rust `String` without freeing it.
///
/// # Safety
/// `pcwstr` must be null or point to a valid null-terminated UTF-16 buffer.
pub unsafe fn pwstr_slice_to_string(pcwstr: PCWSTR) -> String {
    if pcwstr.is_null() {
        return String::new();
    }
    let mut len = 0usize;
    unsafe {
        while *pcwstr.0.add(len) != 0 {
            len += 1;
        }
        let slice = std::slice::from_raw_parts(pcwstr.0, len);
        String::from_utf16_lossy(slice)
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum OutputSampleFormat {
    F32,
    I16,
    I24Packed,
    I24In32,
    I32,
}

#[derive(Debug, Clone, Copy)]
pub struct ParsedWaveFormat {
    pub sample_rate_hz: u32,
    pub channels: u16,
    pub block_align: u16,
    pub bits_per_sample: u16,
    pub valid_bits_per_sample: u16,
    pub capture_format: CaptureSampleFormat,
    pub output_format: OutputSampleFormat,
}

/// Parses a `WAVEFORMATEX` / `WAVEFORMATEXTENSIBLE` pointer returned by `GetMixFormat()`.
///
/// # Safety
/// `wfx` must point to a valid, properly aligned `WAVEFORMATEX` (and `WAVEFORMATEXTENSIBLE`
/// if `wFormatTag == WAVE_FORMAT_EXTENSIBLE` and `cbSize >= 22`).
pub unsafe fn parse_wave_format(wfx: *const WAVEFORMATEX) -> Option<ParsedWaveFormat> {
    if wfx.is_null() {
        return None;
    }
    let base = unsafe { &*wfx };
    let channels = base.nChannels;
    let sample_rate_hz = base.nSamplesPerSec;
    let bits = base.wBitsPerSample;
    let block_align = base.nBlockAlign;

    if channels == 0 || sample_rate_hz == 0 || block_align == 0 {
        return None;
    }

    let tag = u32::from(base.wFormatTag);
    let (is_float, is_pcm, valid_bits) =
        if tag == WAVE_FORMAT_EXTENSIBLE && usize::from(base.cbSize) >= 22 {
            let ext = unsafe { &*(wfx as *const WAVEFORMATEXTENSIBLE) };
            let subformat = ext.SubFormat;
            let valid = unsafe { ext.Samples.wValidBitsPerSample };
            let valid = if valid == 0 { bits } else { valid };
            if subformat == SUBTYPE_IEEE_FLOAT {
                (true, false, valid)
            } else if subformat == KSDATAFORMAT_SUBTYPE_PCM {
                (false, true, valid)
            } else {
                (false, false, valid)
            }
        } else if tag == WAVE_FORMAT_IEEE_FLOAT {
            (true, false, bits)
        } else if tag == WAVE_FORMAT_PCM {
            (false, true, bits)
        } else {
            (false, false, bits)
        };

    let (capture_format, output_format) = if is_float && bits == 32 {
        (CaptureSampleFormat::F32, OutputSampleFormat::F32)
    } else if is_pcm && bits == 16 {
        (CaptureSampleFormat::I16, OutputSampleFormat::I16)
    } else if is_pcm && bits == 24 {
        (
            CaptureSampleFormat::I24Packed,
            OutputSampleFormat::I24Packed,
        )
    } else if is_pcm && bits == 32 && valid_bits <= 24 {
        (CaptureSampleFormat::I32, OutputSampleFormat::I24In32)
    } else if is_pcm && bits == 32 {
        (CaptureSampleFormat::I32, OutputSampleFormat::I32)
    } else {
        return None;
    };

    Some(ParsedWaveFormat {
        sample_rate_hz,
        channels,
        block_align,
        bits_per_sample: bits,
        valid_bits_per_sample: valid_bits,
        capture_format,
        output_format,
    })
}

/// Builds a canonical 48 kHz, 2-channel, 32-bit IEEE float `WAVEFORMATEXTENSIBLE`
/// required by `VIRTUAL_AUDIO_DEVICE_PROCESS_LOOPBACK` (whose `GetMixFormat` returns `E_NOTIMPL`).
pub fn build_stereo_f32_48khz_format() -> WAVEFORMATEXTENSIBLE {
    const SAMPLE_RATE: u32 = 48_000;
    const CHANNELS: u16 = 2;
    const BITS: u16 = 32;
    const BLOCK_ALIGN: u16 = CHANNELS * (BITS / 8);

    let mut wfx = WAVEFORMATEXTENSIBLE::default();
    wfx.Format.wFormatTag = WAVE_FORMAT_EXTENSIBLE as u16;
    wfx.Format.nChannels = CHANNELS;
    wfx.Format.nSamplesPerSec = SAMPLE_RATE;
    wfx.Format.nAvgBytesPerSec = SAMPLE_RATE * u32::from(BLOCK_ALIGN);
    wfx.Format.nBlockAlign = BLOCK_ALIGN;
    wfx.Format.wBitsPerSample = BITS;
    wfx.Format.cbSize = (size_of::<WAVEFORMATEXTENSIBLE>() - size_of::<WAVEFORMATEX>()) as u16;
    wfx.Samples.wValidBitsPerSample = BITS;
    wfx.dwChannelMask = SPEAKER_STEREO_MASK;
    wfx.SubFormat = SUBTYPE_IEEE_FLOAT;
    wfx
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parse_canonical_process_loopback_format() {
        let wfx = build_stereo_f32_48khz_format();
        let parsed = unsafe { parse_wave_format(&wfx.Format) }.expect("valid format");
        assert_eq!(parsed.sample_rate_hz, 48_000);
        assert_eq!(parsed.channels, 2);
        assert_eq!(parsed.block_align, 8);
        assert_eq!(parsed.bits_per_sample, 32);
        assert_eq!(parsed.capture_format, CaptureSampleFormat::F32);
        assert_eq!(parsed.output_format, OutputSampleFormat::F32);
    }

    #[test]
    fn parse_pcm_i16_format() {
        let wfx = WAVEFORMATEX {
            wFormatTag: WAVE_FORMAT_PCM as u16,
            nChannels: 2,
            nSamplesPerSec: 44_100,
            nAvgBytesPerSec: 44_100 * 4,
            nBlockAlign: 4,
            wBitsPerSample: 16,
            cbSize: 0,
        };
        let parsed = unsafe { parse_wave_format(&wfx) }.expect("valid i16 format");
        assert_eq!(parsed.sample_rate_hz, 44_100);
        assert_eq!(parsed.channels, 2);
        assert_eq!(parsed.capture_format, CaptureSampleFormat::I16);
        assert_eq!(parsed.output_format, OutputSampleFormat::I16);
    }
}
