//! Optional, on-device spoken replies through an already installed Microsoft SAPI
//! desktop voice for Brazilian Portuguese. No network, model download, retained
//! audio, microphone or system-volume changes. Plain text is never parsed as XML.
use crate::Post;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;
use std::time::{Duration, Instant};
use windows::core::{w, Interface, IUnknown, PCWSTR, PWSTR};
use windows::Win32::Media::Speech::*;
use windows::Win32::System::Com::*;

static ACTIVE: AtomicBool = AtomicBool::new(false);

pub(crate) fn active() -> bool { ACTIVE.load(Ordering::Acquire) }
const MAX_TEXT_BYTES: usize = 16 * 1024;
const LEVEL_INTERVAL: Duration = Duration::from_millis(40);
const SPEAK_FLAGS: u32 = SPF_ASYNC.0 as u32 | SPF_IS_NOT_XML.0 as u32 | SPF_PURGEBEFORESPEAK.0 as u32;
const PURGE_FLAGS: u32 = SPF_IS_NOT_XML.0 as u32 | SPF_PURGEBEFORESPEAK.0 as u32;

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum SpeechEvent {
    /// SAPI reports that the selected output stream has actually started.
    Started,
    /// SAPI's real output level, from zero to 100; never estimated from text/time.
    Level(u8),
    Error(String),
    /// All utterance objects have been released, including after cancellation/error.
    Stopped,
}

/// Stopping never blocks the UI. The worker purges its own SAPI queue and releases
/// the output on its COM thread, normally after at most one 50 ms notification wait.
pub struct Speaker {
    cancel: Arc<AtomicBool>,
}
impl Speaker {
    pub fn stop(&self) { self.cancel.store(true, Ordering::Release); }
}
impl Drop for Speaker {
    fn drop(&mut self) { self.stop(); }
}

/// Returns before sound starts. Availability/errors arrive through `post`; Started
/// is emitted only for a real SAPI start event. A new utterance is rejected until
/// the previous worker has purged/released its output: callers replacing a reply
/// must stop it and wait for Stopped, rather than queue overlapping voices.
/// `voice_index` addresses only installed Microsoft desktop SAPI pt-BR voices.
pub fn speak(text: String, rate: i32, volume: u16, voice_index: usize, post: Post<SpeechEvent>) -> Result<Speaker, String> {
    if text.trim().is_empty() || text.len() > MAX_TEXT_BYTES || text.contains('\0') {
        return Err("Escreva texto simples de até 16 KiB para a resposta falada, sem caracteres NUL.".into());
    }
    if !(-10..=10).contains(&rate) || volume > 100 || voice_index >= 64 {
        return Err("A fala local exige velocidade de -10 a 10, volume de 0 a 100 e um índice de voz entre 0 e 63.".into());
    }
    ACTIVE.compare_exchange(false, true, Ordering::AcqRel, Ordering::Acquire)
        .map_err(|_| "A resposta anterior ainda está falando ou encerrando. Interrompa-a e aguarde o término antes de iniciar outra.".to_string())?;
    let cancel = Arc::new(AtomicBool::new(false));
    let worker_cancel = cancel.clone();
    if let Err(error) = std::thread::Builder::new().name("anton-local-speech".into()).stack_size(512 * 1024).spawn(move || {
        struct Reservation;
        impl Drop for Reservation {
            fn drop(&mut self) { ACTIVE.store(false, Ordering::Release); }
        }
        let reservation = Reservation;
        if let Err(error) = say(&text, rate, volume, voice_index, &worker_cancel, &post) {
            post(SpeechEvent::Error(error));
        }
        // say's output, event references and COM apartment have all been released.
        drop(reservation);
        post(SpeechEvent::Level(0));
        post(SpeechEvent::Stopped);
    }) {
        ACTIVE.store(false, Ordering::Release);
        return Err(format!("Não foi possível iniciar a resposta falada local: {error}"));
    }
    Ok(Speaker { cancel })
}

struct Apartment;
impl Drop for Apartment {
    fn drop(&mut self) { unsafe { CoUninitialize(); } }
}

struct Synthesis(ISpVoice);
impl Synthesis {
    fn purge(&self) -> Result<(), String> {
        // Synchronous purge on the worker: do not release the single-speaker gate
        // after merely queuing an asynchronous cancellation.
        unsafe { self.0.Speak(PCWSTR::null(), PURGE_FLAGS, None) }
            .map_err(|error| failure("Interrupção da resposta falada", error))
    }
    fn status(&self) -> Result<SPVOICESTATUS, String> {
        let mut status = SPVOICESTATUS::default();
        unsafe { self.0.GetStatus(&mut status, std::ptr::null_mut()) }
            .map_err(|error| failure("Estado da voz local", error))?;
        status.hrLastResult.ok().map_err(|error| failure("Saída da resposta falada", error))?;
        Ok(status)
    }
}
impl Drop for Synthesis {
    fn drop(&mut self) {
        // Also purge on early COM errors/unwinding; the next speaker cannot acquire
        // ACTIVE until this guard and its voice have finished releasing.
        let _ = self.purge();
    }
}

fn say(text: &str, rate: i32, volume: u16, voice_index: usize, cancel: &AtomicBool, post: &Post<SpeechEvent>) -> Result<(), String> {
    if cancel.load(Ordering::Acquire) { return Ok(()); }
    unsafe { CoInitializeEx(None, COINIT_MULTITHREADED).ok() }.map_err(|error| failure("Inicialização da voz local", error))?;
    let _apartment = Apartment;
    let token = local_voice(voice_index)?;
    if cancel.load(Ordering::Acquire) { return Ok(()); }
    let voice: ISpVoice = unsafe { CoCreateInstance(&SpVoice, None, CLSCTX_INPROC_SERVER) }
        .map_err(|error| failure("Síntese local de fala", error))?;
    let synthesis = Synthesis(voice);
    let output: ISpAudio = unsafe { CoCreateInstance(&SpMMAudioOut, None, CLSCTX_INPROC_SERVER) }
        .map_err(|error| failure("Dispositivo local de saída", error))?;
    // Fixed local multimedia output, never a filename/stream supplied by text.
    let interest = (1u64 << SPEI_START_INPUT_STREAM.0) | (1u64 << SPEI_END_INPUT_STREAM.0)
        | (1u64 << SPEI_TTS_AUDIO_LEVEL.0) | (1u64 << SPEI_RESERVED1.0) | (1u64 << SPEI_RESERVED2.0);
    unsafe {
        synthesis.0.SetVoice(&token).map_err(|error| failure("Voz Microsoft pt-BR", error))?;
        synthesis.0.SetOutput(&output, false).map_err(|error| failure("Saída local de fala", error))?;
        synthesis.0.SetRate(rate).map_err(|error| failure("Velocidade da fala", error))?;
        // SAPI's per-voice gain; do not alter the Windows endpoint/system volume.
        synthesis.0.SetVolume(volume).map_err(|error| failure("Volume da resposta", error))?;
        synthesis.0.SetNotifyWin32Event().map_err(|error| failure("Notificações de fala", error))?;
        synthesis.0.SetInterest(interest, interest).map_err(|error| failure("Eventos da resposta falada", error))?;
    }
    if cancel.load(Ordering::Acquire) { return Ok(()); }
    let buffer: Vec<u16> = text.encode_utf16().chain([0]).collect();
    let mut stream = 0;
    unsafe { synthesis.0.Speak(PCWSTR(buffer.as_ptr()), SPEAK_FLAGS, Some(&mut stream)) }
        .map_err(|error| failure("Início da resposta falada", error))?;
    let queued = Instant::now();
    let mut checked = queued;
    let mut emitted_at = queued;
    let mut started = false;
    let mut emitted_level = 0;
    let mut pending_level = None;
    let mut done_without_event = None;
    loop {
        if cancel.load(Ordering::Acquire) { return synthesis.purge(); }
        unsafe { synthesis.0.WaitForNotifyEvent(50) }.map_err(|error| failure("Espera de eventos da fala", error))?;
        for _ in 0..64 {
            if cancel.load(Ordering::Acquire) { return synthesis.purge(); }
            let mut event = SPEVENT::default();
            let mut count = 0;
            unsafe { synthesis.0.GetEvents(1, &mut event, &mut count) }
                .map_err(|error| failure("Leitura dos eventos da fala", error))?;
            if count == 0 { break; }
            let event = Event(event);
            if event.0.ulStreamNum != stream { continue; }
            let id = event.0._bitfield as u32 & 0xffff;
            if id == SPEI_START_INPUT_STREAM.0 as u32 && !started {
                started = true;
                post(SpeechEvent::Started);
            } else if id == SPEI_TTS_AUDIO_LEVEL.0 as u32 && started {
                // Microsoft SAPI SPEVENTENUM: wParam contains output amplitude 0..100.
                pending_level = Some(event.0.wParam.0.min(100) as u8);
            } else if id == SPEI_END_INPUT_STREAM.0 as u32 {
                synthesis.status()?;
                if !started { return Err("A voz encerrou sem confirmar o início da saída. Nenhuma resposta falada foi confirmada.".into()); }
                return Ok(());
            }
        }
        let now = Instant::now();
        // Coalesce real engine levels to at most 25 posts/second. No synthetic
        // waveform is generated if the installed voice does not emit level events.
        if now.duration_since(emitted_at) >= LEVEL_INTERVAL {
            if let Some(level) = pending_level.take() {
                if level != emitted_level { post(SpeechEvent::Level(level)); emitted_level = level; }
                emitted_at = now;
            }
        }
        if now.duration_since(checked) >= Duration::from_millis(250) {
            let status = synthesis.status()?;
            if status.ulLastStreamQueued == stream && status.dwRunningState == SPRS_DONE.0 as u32 {
                // Give already-queued notifications time to drain before treating a
                // stopped engine without END_INPUT_STREAM as an unconfirmed result.
                let since = done_without_event.get_or_insert(now);
                if now.duration_since(*since) >= Duration::from_secs(1) {
                    return Err("A voz local parou sem publicar o evento de término. A conclusão da resposta falada não pôde ser confirmada.".into());
                }
            } else {
                done_without_event = None;
            }
            if !started && now.duration_since(queued) >= Duration::from_secs(15) {
                return Err("A voz local não confirmou o início da saída em 15 segundos; a resposta foi cancelada.".into());
            }
            checked = now;
        }
    }
}

/// Match only preinstalled Microsoft desktop SAPI voices in pt-BR. Do not use a
/// third-party token, another language, OneCore registry copying or online fallback.
fn local_voice(wanted: usize) -> Result<ISpObjectToken, String> {
    unsafe {
        let category: ISpObjectTokenCategory = CoCreateInstance(&SpObjectTokenCategory, None, CLSCTX_INPROC_SERVER)
            .map_err(|error| failure("Catálogo local de vozes", error))?;
        category.SetId(SPCAT_VOICES, false).map_err(|error| failure("Catálogo Microsoft SAPI", error))?;
        let tokens = category.EnumTokens(w!("Language=416"), PCWSTR::null())
            .map_err(|error| failure("Vozes locais em português (Brasil)", error))?;
        let mut count = 0;
        tokens.GetCount(&mut count).map_err(|error| failure("Vozes instaladas", error))?;
        let mut accepted = 0;
        for index in 0..count.min(64) {
            let token = tokens.Item(index).map_err(|error| failure("Voz instalada", error))?;
            let id = take_text(token.GetId().map_err(|error| failure("Identidade da voz local", error))?);
            let id = id.to_ascii_lowercase();
            let Some(name) = id.strip_prefix("hkey_local_machine\\software\\microsoft\\speech\\voices\\tokens\\") else { continue };
            if !name.starts_with("tts_ms_") && !name.starts_with("mstts_") { continue; }
            if accepted == wanted { return Ok(token); }
            accepted += 1;
        }
    }
    Err("A voz Microsoft SAPI pt-BR selecionada não está instalada ou disponível neste Windows. A leitura permanece desligada; nenhum modelo foi baixado e nenhum serviço online foi iniciado.".into())
}

fn failure(stage: &str, error: windows::core::Error) -> String {
    format!("{stage}: {} (HRESULT 0x{:08X}).", error.message(), error.code().0 as u32)
}

unsafe fn take_text(text: PWSTR) -> String {
    let value = if text.is_null() { String::new() } else { text.to_string().unwrap_or_default() };
    CoTaskMemFree(Some(text.0.cast()));
    value
}

/// Keep each transferred event allocation/reference single-owned, even for an
/// unrelated stream or an unexpected event from the installed engine.
struct Event(SPEVENT);
impl Drop for Event {
    fn drop(&mut self) {
        if self.0.lParam.0 == 0 { return; }
        unsafe {
            match self.0._bitfield as u32 >> 16 {
                kind if kind == SPET_LPARAM_IS_OBJECT.0 as u32 || kind == SPET_LPARAM_IS_TOKEN.0 as u32 => {
                    drop(IUnknown::from_raw(self.0.lParam.0 as *mut std::ffi::c_void));
                }
                kind if kind == SPET_LPARAM_IS_POINTER.0 as u32 || kind == SPET_LPARAM_IS_STRING.0 as u32 => {
                    CoTaskMemFree(Some(self.0.lParam.0 as *const std::ffi::c_void));
                }
                _ => {}
            }
        }
    }
}
