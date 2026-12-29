//! Optional adapter for the user's already-installed Zuza-compatible whisper.cpp CLI.
//! No model discovery, shell, background service, audio files or network client.
use super::{VoiceEvent, WakeGate};
use crate::Post;
use smooth_core::utterance::{self, Phrase, Utterance};
use std::fs::{File, OpenOptions};
use std::io::{Read, Write};
use std::os::windows::{fs::{MetadataExt, OpenOptionsExt}, process::CommandExt};
use std::path::Path;
use std::process::{Command, Stdio};
use std::sync::{atomic::{AtomicBool, Ordering}, mpsc};
use std::thread;
use std::time::{Duration, Instant};
use windows::core::HSTRING;
use windows::Win32::Storage::FileSystem::GetDriveTypeW;

fn local_path(raw: &str, engine: bool) -> bool {
    let b = raw.as_bytes();
    if b.len() < 4 || !b[0].is_ascii_alphabetic() || b[1] != b':' || b[2] != b'\\'
        || raw[2..].contains([':', '/', '"']) || raw.chars().any(char::is_control)
        || raw[3..].split('\\').any(|p| p.is_empty() || p.ends_with(['.', ' '])) { return false; }
    let Some(file) = Path::new(raw).file_name().and_then(|n| n.to_str()) else { return false };
    if engine { file.eq_ignore_ascii_case("whisper-cli.exe") }
    else { file.starts_with("ggml-") && file.ends_with(".bin") && !file.contains(".en.") && !file.contains("silero") }
}

// Keep the selected file locked against replacement while in use. Do not traverse
// redirected folders, mapped shares, alternative streams or device namespaces.
fn checked(raw: &str, engine: bool) -> Result<File, String> {
    let bad = if engine { "Escolha o whisper-cli.exe local de uma instalação confiável." }
        else { "Escolha um modelo multilíngue local ggml-*.bin do Whisper." };
    if !local_path(raw, engine) || unsafe { GetDriveTypeW(&HSTRING::from(&raw[..3])) } != 3 { return Err(bad.into()); }
    let path = Path::new(raw);
    let parts: Vec<_> = path.ancestors().collect();
    for p in parts.iter().rev() {
        let meta = std::fs::symlink_metadata(p).map_err(|_| bad.to_string())?;
        if meta.file_attributes() & 0x400 != 0 { return Err(bad.into()); }
    }
    let file = OpenOptions::new().read(true).share_mode(1).open(path).map_err(|_| bad.to_string())?;
    if !file.metadata().is_ok_and(|m| m.is_file() && m.len() != 0) { return Err(bad.into()); }
    Ok(file)
}

fn parse_output(bytes: &[u8]) -> Result<Option<String>, String> {
    if bytes.len() > 8192 { return Err("Resposta de voz excessiva. Descartei a transcrição inteira.".into()); }
    let text = std::str::from_utf8(bytes).map_err(|_| "O modelo não retornou texto UTF-8.")?.trim();
    if text.is_empty() { return Ok(None); }
    if text.chars().any(|c| c.is_control() && !c.is_whitespace()) || text.contains(['[', ']', '<', '>']) {
        return Ok(None);
    }
    Ok(Some(text.split_whitespace().collect::<Vec<_>>().join(" ")))
}

fn transcribe(cli: &str, model: &str, mut pcm: Vec<i16>, cancel: &AtomicBool) -> Result<Option<String>, String> {
    if cancel.load(Ordering::Acquire) { return Ok(None); }
    // The CLI skips very short audio. Add silence only after the voiced-sample gate.
    if pcm.len() < utterance::RATE * 11 / 10 { pcm.resize(utterance::RATE * 11 / 10, 0); }
    let audio = utterance::wave(&pcm).ok_or("Fala inválida ou acima do limite.")?;
    drop(pcm);
    let dir = Path::new(cli).parent().ok_or("Diretório do Whisper inválido.")?;
    let mut cmd = Command::new(cli);
    cmd.current_dir(dir).args(["-m", model, "-l", "pt", "-t", "2", "-ng", "-nt", "-np", "-f", "-"])
        .stdin(Stdio::piped()).stdout(Stdio::piped()).stderr(Stdio::null()).creation_flags(0x08000000);
    // Do not pass the desktop's inherited agent credentials to an optional helper.
    cmd.env_clear();
    for key in ["SystemRoot", "WINDIR", "TEMP", "TMP"] {
        if let Some(value) = std::env::var_os(key) { cmd.env(key, value); }
    }
    let mut child = cmd.spawn().map_err(|_| "Não consegui iniciar o Whisper local. Confira o executável e as bibliotecas.")?;
    let Some((mut input, output)) = child.stdin.take().zip(child.stdout.take()) else {
        let _ = child.kill();
        let _ = child.wait();
        return Err("O processo não disponibilizou os canais de áudio e texto.".into());
    };
    thread::scope(|scope| {
        let writer = thread::Builder::new().name("anton-pcm".into()).spawn_scoped(scope, move || input.write_all(&audio));
        let reader = thread::Builder::new().name("anton-text".into()).spawn_scoped(scope, move || {
            let mut bytes = Vec::new();
            output.take(8193).read_to_end(&mut bytes).map(|_| bytes)
        });
        let deadline = Instant::now() + Duration::from_secs(40);
        let ok = loop {
            if cancel.load(Ordering::Acquire) || writer.is_err() || reader.is_err() || Instant::now() >= deadline { break false; }
            match child.try_wait() {
                Ok(Some(status)) => break status.success(),
                Err(_) => break false,
                Ok(None) => thread::sleep(Duration::from_millis(40)),
            }
        };
        if !ok { let _ = child.kill(); }
        let _ = child.wait();
        let wrote = matches!(writer.map(|t| t.join()), Ok(Ok(Ok(()))));
        let read = reader.map(|t| t.join());
        if cancel.load(Ordering::Acquire) { return Ok(None); }
        if !ok || !wrote { return Err("Falha ou tempo esgotado na transcrição local. Nada foi enviado.".into()); }
        let Ok(Ok(Ok(bytes))) = read else { return Err("Falha ao receber a transcrição local completa.".into()) };
        parse_output(&bytes)
    })
}

pub(super) fn listen(cancel: &AtomicBool, finish: &AtomicBool, post: &Post<VoiceEvent>,
    mut gate: WakeGate, cli: String, model: String) -> Result<(), String> {
    let _engine = checked(&cli, true)?;
    let _model = checked(&model, false)?;
    if cancel.load(Ordering::Acquire) || finish.load(Ordering::Acquire) { return Ok(()); }
    let (send, receive) = mpsc::sync_channel::<Phrase>(1);
    thread::scope(|scope| {
        let producer = thread::Builder::new().name("anton-input".into()).spawn_scoped(scope, move || -> Result<(), String> {
            let mut audio = Utterance::default();
            let mut error = None;
            let mut level = 0;
            let busy = "Outra fala ainda está sendo processada. Descartei o trecho pendente. Repita o pedido.";
            let status = crate::voice_capture::capture(cancel, finish, || post(VoiceEvent::Listening), |frame| {
                let value = (utterance::rms(frame) / 85.0).round().min(100.0) as u8;
                if level != value { level = value; post(VoiceEvent::Level(value)); }
                match audio.push(frame, crate::speech::active()) {
                    Ok(Some(phrase)) => if send.try_send(phrase).is_err() { error = Some(busy); },
                    Err(e) => error = Some(e),
                    Ok(None) => {}
                }
                error.is_none()
            });
            if status.is_err() || error.is_some() { cancel.store(true, Ordering::Release); }
            status?;
            if let Some(e) = error { return Err(e.into()); }
            if !cancel.load(Ordering::Acquire) && finish.load(Ordering::Acquire) {
                post(VoiceEvent::Released);
                if let Some(final_phrase) = audio.finish()? { send.try_send(final_phrase).map_err(|_| busy)?; }
            }
            Ok(())
        }).map_err(|_| "Não foi possível iniciar a captura local.")?;
        let mut failure = None;
        for phrase in receive {
            if cancel.load(Ordering::Acquire) { break; }
            post(VoiceEvent::Processing);
            match transcribe(&cli, &model, phrase.pcm, cancel) {
                Ok(Some(text)) if !cancel.load(Ordering::Acquire) => {
                    super::recognized(&text, &mut gate, post, phrase.playback || crate::speech::active());
                }
                Ok(_) => {}
                Err(e) => { cancel.store(true, Ordering::Release); failure = Some(e); break; }
            }
            if !finish.load(Ordering::Acquire) && !cancel.load(Ordering::Acquire) { post(VoiceEvent::Listening); }
        }
        producer.join().map_err(|_| "A captura local foi encerrada inesperadamente.")??;
        if let Some(e) = failure { return Err(e); }
        Ok(())
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn only_named_local_engine_and_multilingual_model() {
        assert!(local_path(r"C:\Voz\whisper-cli.exe", true));
        assert!(local_path(r"C:\Voz\ggml-small-q5_1.bin", false));
        for path in [r"\\share\whisper-cli.exe", "whisper-cli.exe", r"C:\..\whisper-cli.exe", r"C:\Voz\outro.exe", r"C:\Voz\whisper-cli.exe:a"] {
            assert!(!local_path(path, true));
        }
        assert!(!local_path(r"C:\Voz\ggml-small.en.bin", false));
        assert!(!local_path(r"C:\Voz\ggml-silero-v6.2.0.bin", false));
    }
    #[test]
    fn never_interpret_indicators_or_partial_output() {
        assert!(parse_output(b"[silence]").unwrap().is_none());
        assert!(parse_output(&[0xff]).is_err());
        assert!(parse_output(&[b'a'; 8193]).is_err());
        assert_eq!(parse_output("Ei, Anton,\n  não publique.".as_bytes()).unwrap().as_deref(), Some("Ei, Anton, não publique."));
    }
}
