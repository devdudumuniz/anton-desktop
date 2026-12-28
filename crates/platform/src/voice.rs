//! Explicitly enabled, on-device speech through the installed Microsoft SAPI engine.
//!
//! This deliberately does not use WinRT's online dictation/topic grammars. No audio is
//! retained, no language model is downloaded and no recognizer UI is opened. A local
//! Microsoft SAPI recognizer for pt-BR must already be installed. The activation word
//! is matched against final recognized words; it is not an Alexa-style wake-word model.
use crate::Post;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;
use std::time::{Duration, Instant};
use windows::core::{w, Interface, IUnknown, PCWSTR, PWSTR};
use windows::Win32::Media::Speech::*;
use windows::Win32::System::Com::*;

static ACTIVE: AtomicBool = AtomicBool::new(false);

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum VoiceEvent {
    Listening,
    Transcript(String),
    Error(String),
    Stopped,
}

/// Cancellation never blocks the UI waiting for a COM call. The worker owns the
/// microphone and releases it on its own thread, normally within one 100 ms wait.
pub struct Listener {
    cancel: Arc<AtomicBool>,
}

impl Listener {
    pub fn stop(&self) {
        self.cancel.store(true, Ordering::Release);
    }
}

impl Drop for Listener {
    fn drop(&mut self) {
        self.stop();
    }
}

/// An empty activation word means explicitly started direct dictation. Otherwise
/// say the word before a command, or alone followed by one phrase within 15 seconds.
/// `Listening` is emitted only after the local engine and microphone have started.
pub fn start(wake_word: String, post: Post<VoiceEvent>) -> Result<Listener, String> {
    if wake_word.chars().count() > 64 || wake_word.chars().any(char::is_control) {
        return Err("Use uma palavra de ativação com até 64 caracteres, sem quebras de linha.".into());
    }
    let gate = WakeGate::new(&wake_word);
    if !wake_word.trim().is_empty() && gate.words.is_empty() {
        return Err("A palavra de ativação precisa conter letras ou números.".into());
    }
    ACTIVE.compare_exchange(false, true, Ordering::AcqRel, Ordering::Acquire)
        .map_err(|_| "A escuta anterior ainda está encerrando. Aguarde o estado de microfone desligado.".to_string())?;
    let cancel = Arc::new(AtomicBool::new(false));
    let worker_cancel = cancel.clone();
    let worker_post = post.clone();
    if let Err(error) = std::thread::Builder::new().name("anton-local-voice".into()).stack_size(512 * 1024).spawn(move || {
        struct Reservation;
        impl Drop for Reservation {
            fn drop(&mut self) { ACTIVE.store(false, Ordering::Release); }
        }
        let reservation = Reservation;
        let result = listen(&worker_cancel, &worker_post, gate);
        if let Err(error) = result {
            worker_post(VoiceEvent::Error(error));
        }
        // All SAPI objects have been released before reporting that the mic is off.
        drop(reservation);
        worker_post(VoiceEvent::Stopped);
    }) {
        ACTIVE.store(false, Ordering::Release);
        return Err(format!("Não foi possível iniciar a escuta local: {error}"));
    }
    Ok(Listener { cancel })
}

struct Apartment;
impl Drop for Apartment {
    fn drop(&mut self) { unsafe { CoUninitialize(); } }
}

struct Recognition {
    recognizer: ISpRecognizer,
    context: ISpRecoContext,
    grammar: ISpRecoGrammar,
}

impl Drop for Recognition {
    fn drop(&mut self) {
        unsafe {
            let _ = self.grammar.SetDictationState(SPRS_INACTIVE);
            let _ = self.recognizer.SetRecoState(SPRST_INACTIVE_WITH_PURGE);
        }
    }
}

fn listen(cancel: &AtomicBool, post: &Post<VoiceEvent>, mut gate: WakeGate) -> Result<(), String> {
    if cancel.load(Ordering::Acquire) { return Ok(()); }
    unsafe { CoInitializeEx(None, COINIT_MULTITHREADED).ok() }.map_err(|e| failure("Inicialização de fala local", e))?;
    let _apartment = Apartment;
    let engine = local_portuguese_engine()?;
    if cancel.load(Ordering::Acquire) { return Ok(()); }
    let recognizer: ISpRecognizer = unsafe { CoCreateInstance(&SpInprocRecognizer, None, CLSCTX_INPROC_SERVER) }
        .map_err(|e| failure("Reconhecedor local", e))?;
    unsafe {
        recognizer.SetRecoState(SPRST_INACTIVE).map_err(|e| failure("Preparação do reconhecedor", e))?;
        recognizer.SetRecognizer(&engine).map_err(|e| failure("Modelo local pt-BR", e))?;
        // Do not use speech to train or persist adaptations in the user's profile.
        recognizer.SetPropertyNum(SPPROP_ADAPTATION_ON, 0).map_err(|e| failure("Adaptação de voz desativada", e))?;
        let mut adaptation = 1;
        recognizer.GetPropertyNum(SPPROP_ADAPTATION_ON, &mut adaptation).map_err(|e| failure("Verificação de privacidade da fala", e))?;
        if adaptation != 0 {
            return Err("O reconhecedor local não confirmou a adaptação de voz desativada. O microfone permanece desligado.".into());
        }
    }
    let context = unsafe { recognizer.CreateRecoContext() }.map_err(|e| failure("Contexto de fala", e))?;
    // Explicitly disable retained audio. The application receives final text only.
    unsafe { context.SetAudioOptions(SPAO_NONE, std::ptr::null(), std::ptr::null()) }
        .map_err(|e| failure("Privacidade do áudio", e))?;
    let grammar = unsafe { context.CreateGrammar(1) }.map_err(|e| failure("Gramática local", e))?;
    unsafe { grammar.LoadDictation(PCWSTR::null(), SPLO_STATIC) }
        .map_err(|e| failure("Ditado local pt-BR indisponível", e))?;
    let recognition = Recognition { recognizer, context, grammar };
    // SPFEI includes the SAPI flag-check bits, not just the selected event bits.
    let interest = (1u64 << SPEI_RECOGNITION.0) | (1u64 << SPEI_END_SR_STREAM.0)
        | (1u64 << SPEI_REQUEST_UI.0) | (1u64 << SPEI_RESERVED1.0) | (1u64 << SPEI_RESERVED2.0);
    unsafe {
        recognition.context.SetNotifyWin32Event().map_err(|e| failure("Eventos de fala", e))?;
        recognition.context.SetInterest(interest, interest).map_err(|e| failure("Eventos de reconhecimento", e))?;
    }
    if cancel.load(Ordering::Acquire) { return Ok(()); }
    let input: ISpAudio = unsafe { CoCreateInstance(&SpMMAudioIn, None, CLSCTX_INPROC_SERVER) }
        .map_err(|e| failure("Dispositivo de microfone", e))?;
    unsafe {
        recognition.recognizer.SetInput(&input, false).map_err(|e| failure("Acesso ao microfone", e))?;
        recognition.grammar.SetDictationState(SPRS_ACTIVE).map_err(|e| failure("Ativação do ditado local", e))?;
        recognition.recognizer.SetRecoState(SPRST_ACTIVE_ALWAYS).map_err(|e| failure("Início da escuta", e))?;
    }
    if cancel.load(Ordering::Acquire) { return Ok(()); }
    post(VoiceEvent::Listening);
    while !cancel.load(Ordering::Acquire) {
        unsafe { recognition.context.WaitForNotifyEvent(100) }.map_err(|e| failure("Espera do microfone", e))?;
        for _ in 0..64 {
            if cancel.load(Ordering::Acquire) { return Ok(()); }
            let mut event = SPEVENT::default();
            let mut count = 0;
            unsafe { recognition.context.GetEvents(1, &mut event, &mut count) }.map_err(|e| failure("Leitura de fala", e))?;
            if count == 0 { break; }
            let event = Event(event);
            let id = event.0._bitfield as u32 & 0xffff;
            if id == SPEI_RECOGNITION.0 as u32 {
                let text = unsafe { event.text() }.map_err(|e| failure("Texto reconhecido", e))?;
                if let Some(command) = gate.accept(&text, Instant::now()) {
                    if !cancel.load(Ordering::Acquire) { post(VoiceEvent::Transcript(command)); }
                }
            } else if id == SPEI_END_SR_STREAM.0 as u32 {
                return Err(format!("O microfone encerrou a captura local (código 0x{:08X}). Nenhum áudio foi salvo.", event.0.lParam.0 as u32));
            } else if id == SPEI_REQUEST_UI.0 as u32 {
                return Err("O reconhecedor do Windows exige configuração manual de idioma, microfone ou perfil. A escuta foi encerrada sem abrir diálogos.".into());
            }
        }
    }
    Ok(())
}

/// Only a preinstalled Microsoft desktop SAPI token is accepted. Do not silently
/// select a third-party engine, a different language, or any online fallback.
fn local_portuguese_engine() -> Result<ISpObjectToken, String> {
    unsafe {
        let category: ISpObjectTokenCategory = CoCreateInstance(&SpObjectTokenCategory, None, CLSCTX_INPROC_SERVER)
            .map_err(|e| failure("Catálogo local de fala", e))?;
        category.SetId(SPCAT_RECOGNIZERS, false).map_err(|e| failure("Catálogo SAPI", e))?;
        let tokens = category.EnumTokens(w!("Language=416"), PCWSTR::null()).map_err(|e| failure("Idioma local pt-BR", e))?;
        let mut count = 0;
        tokens.GetCount(&mut count).map_err(|e| failure("Modelos de fala instalados", e))?;
        for index in 0..count.min(64) {
            let token = tokens.Item(index).map_err(|e| failure("Modelo de fala instalado", e))?;
            let id = take_text(token.GetId().map_err(|e| failure("Identidade do modelo local", e))?);
            if id.to_ascii_lowercase().starts_with("hkey_local_machine\\software\\microsoft\\speech\\recognizers\\tokens\\ms-") {
                return Ok(token);
            }
        }
    }
    Err("Este Windows não possui um reconhecedor Microsoft SAPI local para português (Brasil). Uma voz de leitura pt-BR não é um reconhecedor. A escuta permanece desligada e nenhum serviço online foi iniciado.".into())
}

fn failure(stage: &str, error: windows::core::Error) -> String {
    let detail = if error.code().0 as u32 == 0x80070005 {
        "Acesso negado: confira manualmente a permissão do Windows para o microfone. ".to_string()
    } else { String::new() };
    format!("{stage}: {detail}{} (HRESULT 0x{:08X}).", error.message(), error.code().0 as u32)
}

/// SAPI event payloads transfer an owned COM reference or CoTaskMem allocation.
struct Event(SPEVENT);
impl Event {
    unsafe fn text(&self) -> windows::core::Result<String> {
        if (self.0._bitfield as u32 >> 16) != SPET_LPARAM_IS_OBJECT.0 as u32 || self.0.lParam.0 == 0 { return Ok(String::new()); }
        // Borrow the event's reference; Event::drop remains its single owner.
        let raw = self.0.lParam.0 as *mut std::ffi::c_void;
        let object = IUnknown::from_raw_borrowed(&raw).expect("non-null SAPI event");
        let result: ISpRecoResult = object.cast()?;
        let mut text = PWSTR::null();
        let read = result.GetText(0, u32::MAX, true, &mut text, None);
        let text = take_text(text);
        read?;
        Ok(text.chars().take(4096).collect())
    }
}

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

unsafe fn take_text(text: PWSTR) -> String {
    let value = if text.is_null() { String::new() } else { text.to_string().unwrap_or_default() };
    CoTaskMemFree(Some(text.0.cast()));
    value
}

struct WakeGate {
    words: Vec<String>,
    armed_until: Option<Instant>,
}

fn word_spans(text: &str) -> Vec<(usize, usize)> {
    let mut spans = Vec::new();
    let mut start = None;
    for (index, letter) in text.char_indices() {
        if letter.is_alphanumeric() {
            start.get_or_insert(index);
        } else if let Some(begin) = start.take() {
            spans.push((begin, index));
        }
    }
    if let Some(begin) = start { spans.push((begin, text.len())); }
    spans
}

impl WakeGate {
    fn new(word: &str) -> Self {
        Self { words: word_spans(word).into_iter().map(|(a, b)| word[a..b].to_lowercase()).collect(), armed_until: None }
    }

    fn accept(&mut self, text: &str, now: Instant) -> Option<String> {
        let text = text.trim();
        if text.is_empty() { return None; }
        if self.words.is_empty() { return Some(text.to_string()); }
        let spans = word_spans(text);
        let prefix = spans.len() >= self.words.len() && spans.iter().zip(&self.words).all(|(&(a, b), word)| text[a..b].to_lowercase() == *word);
        if prefix {
            let end = spans[self.words.len() - 1].1;
            let command = text[end..].trim_matches(|c: char| c.is_whitespace() || c.is_ascii_punctuation());
            if command.is_empty() {
                self.armed_until = Some(now + Duration::from_secs(15));
                return None;
            }
            self.armed_until = None;
            return Some(command.to_string());
        }
        if self.armed_until.take().is_some_and(|until| now <= until) { return Some(text.to_string()); }
        None
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn activation_requires_whole_leading_words() {
        let now = Instant::now();
        let mut gate = WakeGate::new("Anton");
        assert_eq!(gate.accept("Antonino, continue", now), None);
        assert_eq!(gate.accept("Pergunte ao Anton", now), None);
        assert_eq!(gate.accept("ANTON, me entregue status", now), Some("me entregue status".into()));
        assert_eq!(gate.accept("continue", now), None);
        let mut gate = WakeGate::new("Olá Anton");
        assert_eq!(gate.accept("OLÁ ANTON: continuar", now), Some("continuar".into()));
    }

    #[test]
    fn activation_alone_arms_only_one_phrase_and_expires() {
        let now = Instant::now();
        let mut gate = WakeGate::new("Deda");
        assert_eq!(gate.accept("Deda", now), None);
        assert_eq!(gate.accept("continue esta tarefa", now + Duration::from_secs(1)), Some("continue esta tarefa".into()));
        assert_eq!(gate.accept("outra frase", now + Duration::from_secs(2)), None);
        assert_eq!(gate.accept("Deda", now), None);
        assert_eq!(gate.accept("continue", now + Duration::from_secs(16)), None);
        assert_eq!(WakeGate::new("").accept("Uma ideia nova", now), Some("Uma ideia nova".into()));
    }
}
