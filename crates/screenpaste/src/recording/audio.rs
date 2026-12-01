//! System-audio loopback and/or microphone capture over WASAPI, mixed into one steady
//! 48 kHz stereo `f32le` stream for ffmpeg (C# `AudioCapture`, which used NAudio).
//!
//! Two threads:
//! - the capture thread owns the COM objects: it polls every device every 10 ms, converts
//!   what arrived (core `SourceConverter`) and buffers it per device;
//! - the pump thread, once started, mixes 20 ms of every buffer on a wall-clock schedule and
//!   hands it to the sink (the encoder's audio pipe). A dry device contributes silence, so
//!   ffmpeg's audio input never stalls; a write blocked on a full pipe never delays the
//!   device polling.
//!
//! A device that fails to open (none, in use, unavailable over RDP) is skipped; when none
//! opens, [`AudioCapture::open`] returns `None` and the caller records silently.

use std::ffi::c_void;
use std::io;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{self, RecvTimeoutError};
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};
use std::thread::{self, JoinHandle};
use std::time::{Duration, Instant};

use screenpaste_core::recording::audio_mix::{
    CHUNK_INTERVAL, CHUNK_SAMPLES, Fifo, MIX_CHANNELS, MIX_SAMPLE_RATE, SourceConverter,
    StreamFormat, WAVE_FORMAT_IEEE_FLOAT, WAVE_FORMAT_PCM, mix_chunk, to_f32le,
};
use screenpaste_core::recording::format::AudioSource;
use screenpaste_core::recording::timing::Pacer;
use windows::Win32::Media::Audio::{
    AUDCLNT_BUFFERFLAGS_SILENT, AUDCLNT_E_UNSUPPORTED_FORMAT, AUDCLNT_SHAREMODE_SHARED,
    AUDCLNT_STREAMFLAGS_AUTOCONVERTPCM, AUDCLNT_STREAMFLAGS_LOOPBACK,
    AUDCLNT_STREAMFLAGS_SRC_DEFAULT_QUALITY, IAudioCaptureClient, IAudioClient, IMMDevice,
    IMMDeviceEnumerator, MMDeviceEnumerator, WAVEFORMATEX, WAVEFORMATEXTENSIBLE, eCapture,
    eConsole, eMultimedia, eRender,
};
use windows::Win32::Media::KernelStreaming::{KSDATAFORMAT_SUBTYPE_PCM, WAVE_FORMAT_EXTENSIBLE};
use windows::Win32::Media::Multimedia::KSDATAFORMAT_SUBTYPE_IEEE_FLOAT;
use windows::Win32::System::Com::{
    CLSCTX_ALL, COINIT_MULTITHREADED, CoCreateInstance, CoInitializeEx, CoTaskMemFree,
    CoUninitialize,
};

/// How often the capture thread drains the devices.
const POLL_INTERVAL: Duration = Duration::from_millis(10);
/// WASAPI's buffer, in 100 ns units: 200 ms, well over the polling interval.
const DEVICE_BUFFER_HNS: i64 = 2_000_000;
/// How long `open` waits for the devices to start.
const OPEN_TIMEOUT: Duration = Duration::from_secs(3);
/// Bytes after `WAVEFORMATEX` in a `WAVEFORMATEXTENSIBLE`.
const EXTENSIBLE_EXTRA: u16 = 22;

/// Receives each mixed chunk of `f32le` PCM.
pub(super) type Sink = Box<dyn FnMut(&[u8]) + Send>;

type Buffers = Arc<Mutex<Vec<Fifo>>>;

fn lock(buffers: &Buffers) -> MutexGuard<'_, Vec<Fifo>> {
    buffers.lock().unwrap_or_else(PoisonError::into_inner)
}

/// Live capture of the requested devices.
pub(super) struct AudioCapture {
    stop: Arc<AtomicBool>,
    buffers: Buffers,
    capture: Option<JoinHandle<()>>,
    pump: Option<JoinHandle<()>>,
}

impl AudioCapture {
    /// Open and start the devices `source` asks for, without pumping yet. `None` when no
    /// device started: the recording goes on silently ("degraded").
    pub(super) fn open(source: AudioSource) -> Option<AudioCapture> {
        if source == AudioSource::None {
            return None;
        }
        let stop = Arc::new(AtomicBool::new(false));
        let buffers: Buffers = Arc::new(Mutex::new(Vec::new()));
        let (ready_tx, ready_rx) = mpsc::channel();
        let thread = {
            let (stop, buffers) = (Arc::clone(&stop), Arc::clone(&buffers));
            thread::Builder::new()
                .name("ScreenPaste audio capture".to_owned())
                .spawn(move || capture_thread(source, &stop, &buffers, &ready_tx))
                .ok()?
        };
        match ready_rx.recv_timeout(OPEN_TIMEOUT) {
            Ok(started) if started > 0 => Some(AudioCapture {
                stop,
                buffers,
                capture: Some(thread),
                pump: None,
            }),
            Ok(_) | Err(RecvTimeoutError::Disconnected) => {
                stop.store(true, Ordering::Release);
                let _ = thread.join();
                None
            }
            Err(RecvTimeoutError::Timeout) => {
                // A driver is hanging: leave the thread to exit once it returns.
                stop.store(true, Ordering::Release);
                None
            }
        }
    }

    /// Start feeding mixed chunks to `sink` in real time. What was buffered before (while
    /// ffmpeg started) is dropped so audio lines up with the first frames.
    pub(super) fn start_pump(&mut self, sink: Sink) -> io::Result<()> {
        if self.pump.is_some() {
            return Ok(());
        }
        let (stop, buffers) = (Arc::clone(&self.stop), Arc::clone(&self.buffers));
        let pump = thread::Builder::new()
            .name("ScreenPaste audio pump".to_owned())
            .spawn(move || pump_thread(&stop, &buffers, sink))?;
        self.pump = Some(pump);
        Ok(())
    }

    /// Ask both threads to stop (they notice within one tick).
    pub(super) fn request_stop(&self) {
        self.stop.store(true, Ordering::Release);
    }

    /// True once the pump has returned (or never started), so no more PCM will be written.
    pub(super) fn pump_finished(&self) -> bool {
        self.pump.as_ref().is_none_or(JoinHandle::is_finished)
    }
}

impl Drop for AudioCapture {
    fn drop(&mut self) {
        self.request_stop();
        // The capture thread only polls the devices: it returns within one interval.
        if let Some(capture) = self.capture.take() {
            let _ = capture.join();
        }
        // A pump still blocked writing to a stalled ffmpeg returns once that write ends (it
        // holds its own reference to the pipe): never hang the caller on it.
        if let Some(pump) = self.pump.take() {
            if pump.is_finished() {
                let _ = pump.join();
            }
        }
    }
}

fn pump_thread(stop: &AtomicBool, buffers: &Buffers, mut sink: Sink) {
    for fifo in lock(buffers).iter_mut() {
        fifo.clear();
    }
    let mut chunk = vec![0.0f32; CHUNK_SAMPLES];
    let mut bytes = Vec::with_capacity(CHUNK_SAMPLES * 4);
    let start = Instant::now();
    let mut pacer = Pacer::new(CHUNK_INTERVAL);
    while !stop.load(Ordering::Acquire) {
        mix_chunk(&mut lock(buffers), &mut chunk);
        to_f32le(&chunk, &mut bytes);
        sink(&bytes);
        let wait = pacer.tick_done(start.elapsed());
        if !wait.is_zero() {
            thread::sleep(wait);
        }
    }
}

fn capture_thread(
    source: AudioSource,
    stop: &AtomicBool,
    buffers: &Buffers,
    ready: &mpsc::Sender<usize>,
) {
    // SAFETY: initialising COM for this new thread; balanced by CoUninitialize below once
    // every COM object of the thread is released.
    if unsafe { CoInitializeEx(None, COINIT_MULTITHREADED) }.is_err() {
        let _ = ready.send(0);
        return;
    }
    let mut devices = open_devices(source);
    *lock(buffers) = devices.iter().map(|_| Fifo::for_mix()).collect();
    let _ = ready.send(devices.len());

    while !stop.load(Ordering::Acquire) && !devices.is_empty() {
        {
            let mut fifos = lock(buffers);
            for (device, fifo) in devices.iter_mut().zip(fifos.iter_mut()) {
                if device.alive && device.drain(fifo).is_err() {
                    // Unplugged or invalidated: it stays silent from now on.
                    device.alive = false;
                }
            }
        }
        thread::sleep(POLL_INTERVAL);
    }

    for device in &devices {
        // SAFETY: stopping a client this thread started.
        unsafe {
            let _ = device.client.Stop();
        }
    }
    drop(devices);
    // SAFETY: pairs with the successful CoInitializeEx above; no COM object is left.
    unsafe { CoUninitialize() };
}

/// The started devices `source` asks for: system loopback first, then the microphone.
fn open_devices(source: AudioSource) -> Vec<Device> {
    // SAFETY: COM is initialised on this thread.
    let enumerator: IMMDeviceEnumerator =
        match unsafe { CoCreateInstance(&MMDeviceEnumerator, None, CLSCTX_ALL) } {
            Ok(e) => e,
            Err(_) => return Vec::new(),
        };
    let wanted = [(source.wants_system(), true), (source.wants_mic(), false)];
    wanted
        .into_iter()
        .filter(|(wanted, _)| *wanted)
        .filter_map(|(_, loopback)| Device::open(&enumerator, loopback).ok())
        .collect()
}

/// One started WASAPI capture stream.
struct Device {
    client: IAudioClient,
    capture: IAudioCaptureClient,
    converter: SourceConverter,
    alive: bool,
}

impl Device {
    /// Open the default render device in loopback, or the default capture device, in
    /// shared mode, and start it.
    fn open(enumerator: &IMMDeviceEnumerator, loopback: bool) -> windows::core::Result<Device> {
        let (flow, role) = if loopback {
            (eRender, eMultimedia)
        } else {
            (eCapture, eConsole)
        };
        let base_flags = if loopback {
            AUDCLNT_STREAMFLAGS_LOOPBACK
        } else {
            0
        };
        // SAFETY: COM calls on objects created on this thread.
        unsafe {
            let device = enumerator.GetDefaultAudioEndpoint(flow, role)?;
            // Let the audio engine convert to the mix format (its resampler beats ours);
            // where it refuses, take the device's own format and convert here.
            let (client, format) = match init_converting(&device, base_flags) {
                Ok(client) => (client, StreamFormat::mix()),
                Err(_) => init_native(&device, base_flags)?,
            };
            let capture: IAudioCaptureClient = client.GetService()?;
            client.Start()?;
            Ok(Device {
                client,
                capture,
                converter: SourceConverter::new(format),
                alive: true,
            })
        }
    }

    /// Move every waiting packet into `fifo`.
    fn drain(&mut self, fifo: &mut Fifo) -> windows::core::Result<()> {
        let block = self.converter.format().block_align();
        loop {
            // SAFETY: COM calls on this thread's capture client; the buffer GetBuffer hands
            // out is read only before the matching ReleaseBuffer, within its reported size.
            unsafe {
                if self.capture.GetNextPacketSize()? == 0 {
                    return Ok(());
                }
                let mut data: *mut u8 = std::ptr::null_mut();
                let (mut frames, mut flags) = (0u32, 0u32);
                self.capture
                    .GetBuffer(&mut data, &mut frames, &mut flags, None, None)?;
                if frames == 0 {
                    return Ok(());
                }
                if flags & AUDCLNT_BUFFERFLAGS_SILENT.0 as u32 != 0 || data.is_null() {
                    self.converter.push_silence(frames as usize, fifo);
                } else {
                    let bytes = std::slice::from_raw_parts(data, frames as usize * block);
                    self.converter.push(bytes, fifo);
                }
                self.capture.ReleaseBuffer(frames)?;
            }
        }
    }
}

/// The mixed stream's format as a `WAVEFORMATEX`.
fn mix_wave_format() -> WAVEFORMATEX {
    let block_align = MIX_CHANNELS * 4;
    WAVEFORMATEX {
        wFormatTag: WAVE_FORMAT_IEEE_FLOAT,
        nChannels: MIX_CHANNELS,
        nSamplesPerSec: MIX_SAMPLE_RATE,
        nAvgBytesPerSec: MIX_SAMPLE_RATE * block_align as u32,
        nBlockAlign: block_align,
        wBitsPerSample: 32,
        cbSize: 0,
    }
}

/// A client delivering the mix format, converted by the audio engine.
///
/// # Safety
/// COM must be initialised on the calling thread.
unsafe fn init_converting(device: &IMMDevice, flags: u32) -> windows::core::Result<IAudioClient> {
    let format = mix_wave_format();
    // SAFETY: per the contract; `format` outlives Initialize, which copies it.
    unsafe {
        let client: IAudioClient = device.Activate(CLSCTX_ALL, None)?;
        client.Initialize(
            AUDCLNT_SHAREMODE_SHARED,
            flags | AUDCLNT_STREAMFLAGS_AUTOCONVERTPCM | AUDCLNT_STREAMFLAGS_SRC_DEFAULT_QUALITY,
            DEVICE_BUFFER_HNS,
            0,
            &format,
            None,
        )?;
        Ok(client)
    }
}

/// A fresh client in the device's own mix format (a client whose Initialize failed cannot
/// be initialised again), with that format.
///
/// # Safety
/// COM must be initialised on the calling thread.
unsafe fn init_native(
    device: &IMMDevice,
    flags: u32,
) -> windows::core::Result<(IAudioClient, StreamFormat)> {
    // SAFETY: per the contract; GetMixFormat's allocation is read while alive and freed
    // with CoTaskMemFree exactly once.
    unsafe {
        let client: IAudioClient = device.Activate(CLSCTX_ALL, None)?;
        let mix = client.GetMixFormat()?;
        let format = stream_format(mix);
        let result = match format {
            Some(_) => client.Initialize(
                AUDCLNT_SHAREMODE_SHARED,
                flags,
                DEVICE_BUFFER_HNS,
                0,
                mix,
                None,
            ),
            None => Err(AUDCLNT_E_UNSUPPORTED_FORMAT.into()),
        };
        CoTaskMemFree(Some(mix as *const c_void));
        result?;
        let format =
            format.ok_or_else(|| windows::core::Error::from(AUDCLNT_E_UNSUPPORTED_FORMAT))?;
        Ok((client, format))
    }
}

/// Decode a WASAPI format description; `None` for formats the converter cannot read.
///
/// # Safety
/// `format` must point to a valid `WAVEFORMATEX`, followed by the `cbSize` extra bytes it
/// declares.
unsafe fn stream_format(format: *const WAVEFORMATEX) -> Option<StreamFormat> {
    if format.is_null() {
        return None;
    }
    // SAFETY: per the contract; both structs are packed, so they are read unaligned, and
    // the extensible part only when cbSize says it is there.
    let base = unsafe { std::ptr::read_unaligned(format) };
    let tag = if u32::from(base.wFormatTag) == WAVE_FORMAT_EXTENSIBLE
        && base.cbSize >= EXTENSIBLE_EXTRA
    {
        // SAFETY: as above.
        let ext = unsafe { std::ptr::read_unaligned(format as *const WAVEFORMATEXTENSIBLE) };
        let sub_format = ext.SubFormat;
        if sub_format == KSDATAFORMAT_SUBTYPE_IEEE_FLOAT {
            WAVE_FORMAT_IEEE_FLOAT
        } else if sub_format == KSDATAFORMAT_SUBTYPE_PCM {
            WAVE_FORMAT_PCM
        } else {
            return None;
        }
    } else {
        base.wFormatTag
    };
    StreamFormat::from_wave(
        tag,
        base.nChannels,
        base.nSamplesPerSec,
        base.wBitsPerSample,
    )
}
