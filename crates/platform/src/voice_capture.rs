//! Optional microphone capture: default Windows console input, mono signed PCM16
//! little-endian at 16 kHz. WASAPI owns its native packets; no pointers to Rust
//! audio buffers are retained by the driver. No files, services or volume changes.
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::{Duration, Instant};
use windows::core::{Error, PCWSTR};
use windows::Win32::Foundation::{CloseHandle, HANDLE, WAIT_OBJECT_0, WAIT_TIMEOUT};
use windows::Win32::Media::Audio::*;
use windows::Win32::System::Com::*;
use windows::Win32::System::Threading::{CreateEventW, WaitForSingleObject};

const RATE: u32 = 16_000;
const BLOCK: usize = 1_280; // 80 ms at 16 kHz; final finish block may be shorter.
static ACTIVE: AtomicBool = AtomicBool::new(false);

/// Runs on the caller's worker thread; `ready` runs only after Start succeeds.
/// `frame` is synchronous and must return promptly: false stops without another
/// callback. `cancel` discards pending samples; `finish` first stops capture, drains
/// its bounded native tail, and delivers at most one final partial block. A gap
/// after the first packet invalidates the pending utterance instead of ending it
/// successfully. Neither flag writes or retains a recording.
pub fn capture(
    cancel: &AtomicBool,
    finish: &AtomicBool,
    ready: impl FnOnce(),
    mut frame: impl FnMut(&[i16]) -> bool,
) -> Result<(), String> {
    if ending(cancel, finish) { return Ok(()); }
    ACTIVE.compare_exchange(false, true, Ordering::AcqRel, Ordering::Acquire)
        .map_err(|_| "A captura anterior ainda está ativa ou encerrando.".to_string())?;
    let _reservation = Reservation;
    unsafe { CoInitializeEx(None, COINIT_MULTITHREADED).ok() }
        .map_err(|error| failure("Inicialização da captura local", error))?;
    let _apartment = Apartment;
    // Declared before all audio interfaces, so their release precedes CloseHandle.
    let notify = Notification(unsafe { CreateEventW(None, false, false, PCWSTR::null()) }
        .map_err(|error| failure("Evento da captura", error))?);
    let devices: IMMDeviceEnumerator = unsafe { CoCreateInstance(&MMDeviceEnumerator, None, CLSCTX_INPROC_SERVER) }
        .map_err(|error| failure("Catálogo de entrada de áudio", error))?;
    let device = unsafe { devices.GetDefaultAudioEndpoint(eCapture, eConsole) }
        .map_err(|error| failure("Microfone padrão do Windows", error))?;
    let client: IAudioClient = unsafe { device.Activate(CLSCTX_ALL, None) }
        .map_err(|error| failure("Ativação do microfone", error))?;
    let format = WAVEFORMATEX {
        wFormatTag: 1, // WAVE_FORMAT_PCM. Windows PCM16 is little-endian.
        nChannels: 1, nSamplesPerSec: RATE, nAvgBytesPerSec: RATE * 2,
        nBlockAlign: 2, wBitsPerSample: 16, cbSize: 0,
    };
    unsafe {
        // The Windows audio engine performs any channel/rate conversion. An
        // unsupported format is an error, never a silently different PCM stream.
        client.Initialize(AUDCLNT_SHAREMODE_SHARED,
            AUDCLNT_STREAMFLAGS_EVENTCALLBACK | AUDCLNT_STREAMFLAGS_AUTOCONVERTPCM | AUDCLNT_STREAMFLAGS_NOPERSIST,
            1_000_000, 0, &format, None)
            .map_err(|error| failure("PCM mono de 16 kHz indisponível", error))?;
        client.SetEventHandle(notify.0).map_err(|error| failure("Notificação do microfone", error))?;
    }
    let maximum = unsafe { client.GetBufferSize() }.map_err(|error| failure("Buffer de captura", error))?;
    if maximum == 0 || maximum > RATE {
        return Err("O dispositivo informou um buffer de captura fora dos limites deste módulo.".into());
    }
    let mut stream = Stream { client, started: false };
    let source: IAudioCaptureClient = unsafe { stream.client.GetService() }
        .map_err(|error| failure("Leitura do microfone", error))?;
    let mut scratch = Samples(vec![0; maximum as usize]);
    let mut block = Samples(vec![0; BLOCK]);
    let mut filled = 0;
    if ending(cancel, finish) { return Ok(()); }
    unsafe { stream.client.Start() }.map_err(|error| failure("Início da captura", error))?;
    stream.started = true;
    if cancel.load(Ordering::Acquire) { return stream.stop(); }
    ready();
    let result = (|| -> Result<End, String> {
        let mut first_packet = true;
        let mut received = Instant::now();
        let mut tail = FinishDrain::new(maximum);
        loop {
            if cancel.load(Ordering::Acquire) { return Ok(End::Cancelled); }
            tail.request(finish, &mut stream)?;
            // Stop freezes the existing WASAPI packets. Do not wait for new
            // audio after release, or discard packets already captured for F8.
            if !tail.active() {
                match unsafe { WaitForSingleObject(notify.0, 40) } {
                    WAIT_OBJECT_0 | WAIT_TIMEOUT => {}
                    _ => return Err(failure("Espera da captura", Error::from_thread())),
                }
            }
            // Bound one drain pass. No packet is held while invoking user code.
            for _ in 0..64 {
                if cancel.load(Ordering::Acquire) { return Ok(End::Cancelled); }
                tail.request(finish, &mut stream)?;
                let next = unsafe { source.GetNextPacketSize() }.map_err(|error| failure("Pacote de captura", error))?;
                if next == 0 {
                    if tail.active() { return Ok(End::Finished); }
                    break;
                }
                let (mut data, mut frames, mut flags) = (std::ptr::null_mut(), 0, 0);
                unsafe { source.GetBuffer(&mut data, &mut frames, &mut flags, None, None) }
                    .map_err(|error| failure("Acesso ao pacote de captura", error))?;
                // AUDCLNT_S_BUFFER_EMPTY acquires no packet and requires no release.
                if frames == 0 {
                    if tail.active() { return Ok(End::Finished); }
                    break;
                }
                let packet = Packet { source: &source, frames, released: false };
                if frames > maximum {
                    return Err("O dispositivo retornou um pacote de captura maior que seu buffer.".into());
                }
                tail.packet(frames)?;
                if !first_packet && flags & AUDCLNT_BUFFERFLAGS_DATA_DISCONTINUITY.0 as u32 != 0 {
                    return Err("O Windows informou uma interrupção no áudio. A captura foi encerrada para evitar uma transcrição incompleta.".into());
                }
                let count = frames as usize;
                if flags & AUDCLNT_BUFFERFLAGS_SILENT.0 as u32 != 0 {
                    scratch.0[..count].fill(0);
                } else {
                    if data.is_null() { return Err("O dispositivo não forneceu dados para o pacote de captura.".into()); }
                    // Copy bytes, not an aligned i16 reference into foreign memory.
                    // PCM format and maximum length were fixed/checked above.
                    unsafe { std::ptr::copy_nonoverlapping(data, scratch.0.as_mut_ptr().cast::<u8>(), count * 2); }
                }
                packet.release()?;
                first_packet = false;
                received = Instant::now();
                let mut offset = 0;
                while offset < count {
                    if cancel.load(Ordering::Acquire) { return Ok(End::Cancelled); }
                    // A release during this copy freezes the stream but keeps
                    // the rest of this already-owned packet, including its
                    // final phoneme. Cancellation still discards it immediately.
                    tail.request(finish, &mut stream)?;
                    let n = (BLOCK - filled).min(count - offset);
                    block.0[filled..filled + n].copy_from_slice(&scratch.0[offset..offset + n]);
                    filled += n;
                    offset += n;
                    if filled == BLOCK {
                        if !frame(&block.0) { return Ok(End::Consumer); }
                        filled = 0;
                    }
                }
                scratch.0[..count].fill(0);
            }
            if received.elapsed() >= Duration::from_secs(5) {
                return Err("O microfone não entregou pacotes durante cinco segundos. A captura foi encerrada.".into());
            }
        }
    })();
    // Stop before a final callback, and before releasing service/client/event.
    let stopped = stream.stop();
    match (result, stopped) {
        (Err(error), _) | (_, Err(error)) => Err(error),
        (Ok(End::Finished), Ok(())) if !cancel.load(Ordering::Acquire) && filled > 0 => {
            let _ = frame(&block.0[..filled]);
            Ok(())
        }
        _ => Ok(()),
    }
}

fn ending(cancel: &AtomicBool, finish: &AtomicBool) -> bool {
    cancel.load(Ordering::Acquire) || finish.load(Ordering::Acquire)
}
enum End { Cancelled, Finished, Consumer }

/// A stopped stream cannot legitimately produce more than its negotiated
/// buffer. Bound packets and elapsed drain time too, including faulty drivers.
/// The packet copied before Stop is kept separately in scratch and is not
/// charged twice against the native-buffer allowance.
struct FinishDrain {
    started: Option<Instant>,
    remaining: u32,
    packets: u32,
}
impl FinishDrain {
    fn new(maximum: u32) -> Self { Self { started: None, remaining: maximum, packets: 0 } }
    fn active(&self) -> bool { self.started.is_some() }
    fn request(&mut self, finish: &AtomicBool, stream: &mut Stream) -> Result<(), String> {
        if !self.active() && finish.load(Ordering::Acquire) {
            stream.stop()?;
            self.started = Some(Instant::now());
        }
        Ok(())
    }
    fn packet(&mut self, frames: u32) -> Result<(), String> {
        if let Some(started) = self.started {
            if self.packets >= 64 || frames > self.remaining || started.elapsed() > Duration::from_millis(250) {
                return Err("Não foi possível finalizar o áudio dentro dos limites. A fala incompleta foi descartada.".into());
            }
            self.packets += 1;
            self.remaining -= frames;
        }
        Ok(())
    }
}

struct Reservation;
impl Drop for Reservation {
    fn drop(&mut self) { ACTIVE.store(false, Ordering::Release); }
}
struct Apartment;
impl Drop for Apartment {
    fn drop(&mut self) { unsafe { CoUninitialize(); } }
}
struct Notification(HANDLE);
impl Drop for Notification {
    fn drop(&mut self) { unsafe { let _ = CloseHandle(self.0); } }
}
struct Stream { client: IAudioClient, started: bool }
impl Stream {
    fn stop(&mut self) -> Result<(), String> {
        if self.started {
            unsafe { self.client.Stop() }.map_err(|error| failure("Encerramento do microfone", error))?;
            self.started = false;
        }
        Ok(())
    }
}
impl Drop for Stream {
    fn drop(&mut self) { let _ = self.stop(); }
}

/// A successful GetBuffer owns one native packet until exactly one release.
struct Packet<'a> { source: &'a IAudioCaptureClient, frames: u32, released: bool }
impl Packet<'_> {
    fn release(mut self) -> Result<(), String> {
        self.released = true;
        unsafe { self.source.ReleaseBuffer(self.frames) }.map_err(|error| failure("Liberação do pacote de captura", error))
    }
}
impl Drop for Packet<'_> {
    fn drop(&mut self) {
        if !self.released { unsafe { let _ = self.source.ReleaseBuffer(self.frames); } }
    }
}

/// Only the fixed-size block and one bounded native packet are copied. Erase them
/// on normal completion, early errors and unwinding, without logging their values.
struct Samples(Vec<i16>);
impl Drop for Samples {
    fn drop(&mut self) {
        for value in &mut self.0 { unsafe { std::ptr::write_volatile(value, 0); } }
    }
}
fn failure(stage: &str, error: Error) -> String {
    format!("{stage} (HRESULT 0x{:08X}). Nenhum áudio foi salvo.", error.code().0 as u32)
}
