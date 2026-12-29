//! Picking a file, and picking a colour from the screen.
use crate::jobs::{Link, Msg};
use smooth_core::color::Color;
use smooth_core::i18n::tr;
use std::sync::atomic::{AtomicI64, AtomicU8, Ordering::SeqCst};
use windows::core::*;
use windows::Win32::Foundation::*;
use windows::Win32::Graphics::Gdi::*;
use windows::Win32::System::Com::*;
use windows::Win32::UI::Input::KeyboardAndMouse::VK_ESCAPE;
use windows::Win32::UI::Shell::Common::COMDLG_FILTERSPEC;
use windows::Win32::UI::Shell::*;
use windows::Win32::UI::WindowsAndMessaging::*;

/// Blocks, so call it on its own thread.
pub fn file() -> Option<String> {
    unsafe {
        CoUninitialize();
        let _ = CoInitializeEx(None, COINIT_APARTMENTTHREADED);
        let d: IFileOpenDialog = CoCreateInstance(&FileOpenDialog, None, CLSCTX_ALL).ok()?;
        let name = HSTRING::from(tr("Picture"));
        d.SetFileTypes(&[COMDLG_FILTERSPEC { pszName: PCWSTR(name.as_ptr()), pszSpec: w!("*.png;*.ico;*.jpg;*.jpeg;*.webp;*.bmp") }]).ok()?;
        d.Show(None).ok()?;
        d.GetResult().ok()?.GetDisplayName(SIGDN_FILESYSPATH).ok().map(smooth_platform::util::take)
    }
}

/// User consent applies to a single file. Do not resolve shortcuts or add to Recent.
pub fn local_file(vesta: bool) -> Option<String> {
    unsafe {
        // util::thread initializes this worker as MTA. The native picker needs STA.
        CoUninitialize();
        CoInitializeEx(None, COINIT_APARTMENTTHREADED).ok().ok()?;
        let result = (|| -> Option<String> {
            let dialog: IFileOpenDialog = CoCreateInstance(&FileOpenDialog, None, CLSCTX_ALL).ok()?;
            let (name, spec, title) = if vesta {
                (w!("Exportação do VESTA"), w!("*.json"), w!("Consultar uma exportação do VESTA localmente"))
            } else {
                (w!("Texto ou Markdown"), w!("*.txt;*.md"), w!("Resumir um arquivo localmente, sem enviar a agentes"))
            };
            dialog.SetOptions(FOS_FILEMUSTEXIST | FOS_PATHMUSTEXIST | FOS_FORCEFILESYSTEM
                | FOS_NOCHANGEDIR | FOS_DONTADDTORECENT | FOS_NODEREFERENCELINKS).ok()?;
            dialog.SetTitle(title).ok()?;
            dialog.SetFileTypes(&[COMDLG_FILTERSPEC { pszName: name, pszSpec: spec }]).ok()?;
            dialog.Show(None).ok()?;
            dialog.GetResult().ok()?.GetDisplayName(SIGDN_FILESYSPATH).ok().map(smooth_platform::util::take)
        })();
        CoUninitialize();
        result
    }
}

/// Blocks until explicit native selection/cancellation; call off the UI thread.
/// Returns only one local path as plain reference data, never its contents or
/// permission to recursively read, upload, execute or monitor that path.
pub fn context_path(folder: bool) -> Option<String> {
    // util::thread normally owns an MTA apartment. Give this modal picker its
    // own STA instead of uninitializing or changing the caller's COM lifetime.
    std::thread::Builder::new().name("anton-context-picker".into()).spawn(move || {
        struct Apartment;
        impl Drop for Apartment {
            fn drop(&mut self) { unsafe { CoUninitialize(); } }
        }
        unsafe {
            CoInitializeEx(None, COINIT_APARTMENTTHREADED | COINIT_DISABLE_OLE1DDE).ok().ok()?;
            let _apartment = Apartment;
            let dialog: IFileOpenDialog = CoCreateInstance(&FileOpenDialog, None, CLSCTX_INPROC_SERVER).ok()?;
            let mut flags = FOS_FORCEFILESYSTEM | FOS_PATHMUSTEXIST | FOS_NOCHANGEDIR
                | FOS_DONTADDTORECENT | FOS_NODEREFERENCELINKS;
            if folder { flags |= FOS_PICKFOLDERS; } else { flags |= FOS_FILEMUSTEXIST; }
            dialog.SetOptions(flags).ok()?;
            dialog.SetTitle(if folder { w!("Referenciar uma pasta local") } else { w!("Referenciar um arquivo local") }).ok()?;
            dialog.SetOkButtonLabel(w!("Referenciar")).ok()?;
            dialog.Show(None).ok()?;
            let item = dialog.GetResult().ok()?;
            let path = smooth_platform::util::take(item.GetDisplayName(SIGDN_FILESYSPATH).ok()?);
            context_local_path(&path, folder).then_some(path)
        }
    }).ok()?.join().ok().flatten()
}

/// Validate only the selected path and ancestor metadata, root first. Do not
/// canonicalize through reparse points or open a file to inspect its contents.
/// This is a point-in-time reference check; callers must revalidate before any
/// separately authorized future read, especially after a file/folder is moved.
fn context_local_path(raw: &str, folder: bool) -> bool {
    use std::os::windows::fs::MetadataExt;
    use std::path::Path;
    let bytes = raw.as_bytes();
    if raw.len() > 32_000 || bytes.len() < 3 || !bytes[0].is_ascii_alphabetic() || bytes[1] != b':' || bytes[2] != b'\\'
        || raw[2..].contains([':', '/', '"'])
        || raw.chars().any(|c| c.is_control() || matches!(c, '\u{061c}' | '\u{200b}'..='\u{200f}' | '\u{202a}'..='\u{202e}'
            | '\u{2060}' | '\u{2066}'..='\u{2069}' | '\u{feff}')) { return false; }
    let body = &raw[3..];
    if !body.is_empty() && body.split('\\').any(|part| {
        let stem = part.split('.').next().unwrap_or(part).to_ascii_uppercase();
        part.is_empty() || matches!(part, "." | "..") || part.ends_with(['.', ' '])
            || matches!(stem.as_str(), "CON" | "PRN" | "AUX" | "NUL" | "CLOCK$" | "CONIN$" | "CONOUT$")
            || ["COM", "LPT"].iter().any(|prefix| stem.strip_prefix(*prefix).is_some_and(|suffix|
                matches!(suffix, "1" | "2" | "3" | "4" | "5" | "6" | "7" | "8" | "9" | "¹" | "²" | "³")))
    }) { return false; }
    // DRIVE_FIXED. Reject mapped shares, UNC/device namespaces, removable media
    // and unknown/offline roots before touching selected-path metadata.
    if unsafe { windows::Win32::Storage::FileSystem::GetDriveTypeW(&HSTRING::from(&raw[..3])) } != 3 { return false; }
    let path = Path::new(raw);
    if !path.is_absolute() { return false; }
    let ancestors: Vec<_> = path.ancestors().collect();
    for ancestor in ancestors.iter().rev() {
        let Ok(meta) = std::fs::symlink_metadata(ancestor) else { return false };
        if meta.file_attributes() & 0x400 != 0 { return false; } // FILE_ATTRIBUTE_REPARSE_POINT.
        if *ancestor == path {
            if folder && !meta.is_dir() || !folder && !meta.is_file() { return false; }
        } else if !meta.is_dir() { return false; }
    }
    true
}

/// Where the pointer is while a colour is being picked: x above, y below.
static AT: AtomicI64 = AtomicI64::new(0);
static STATE: AtomicU8 = AtomicU8::new(IDLE);
const IDLE: u8 = 0;
const LOOKING: u8 = 1;
const TAKEN: u8 = 2;
const DROPPED: u8 = 3;

fn under(x: i32, y: i32) -> Color {
    unsafe {
        let dc = GetDC(None);
        let c = GetPixel(dc, x, y).0;
        ReleaseDC(None, dc);
        smooth_core::color::rgb((c & 0xff) << 16 | (c & 0xff00) | (c >> 16 & 0xff))
    }
}
fn finish(state: u8) -> LRESULT {
    STATE.store(state, SeqCst);
    unsafe { PostQuitMessage(0) };
    LRESULT(1)
}
// Reading a pixel can take a whole frame, and every movement of the mouse waits for this
// function. So it only writes down where the pointer is.
unsafe extern "system" fn mouse(code: i32, w: WPARAM, l: LPARAM) -> LRESULT {
    unsafe {
        if code == HC_ACTION as i32 && STATE.load(SeqCst) == LOOKING {
            let p = (*(l.0 as *const MSLLHOOKSTRUCT)).pt;
            AT.store((p.x as i64) << 32 | p.y as u32 as i64, SeqCst);
            match w.0 as u32 {
                // Both the press and the release are ours, so nothing under the pointer is clicked.
                WM_LBUTTONDOWN | WM_RBUTTONDOWN => return LRESULT(1),
                WM_LBUTTONUP => return finish(TAKEN),
                WM_RBUTTONUP => return finish(DROPPED),
                _ => {}
            }
        }
        CallNextHookEx(None, code, w, l)
    }
}
unsafe extern "system" fn keys(code: i32, w: WPARAM, l: LPARAM) -> LRESULT {
    unsafe {
        if code == HC_ACTION as i32 && (*(l.0 as *const KBDLLHOOKSTRUCT)).vkCode == VK_ESCAPE.0 as u32 {
            return finish(DROPPED);
        }
        CallNextHookEx(None, code, w, l)
    }
}

/// Follow the pointer until a click, Esc or the right button.
pub fn colour(link: &Link) {
    if STATE.compare_exchange(IDLE, LOOKING, SeqCst, SeqCst).is_err() {
        return;
    }
    let (x, y) = smooth_platform::util::cursor();
    AT.store((x as i64) << 32 | y as u32 as i64, SeqCst);
    smooth_platform::util::thread("colour hook", || unsafe {
        let hooks = [SetWindowsHookExW(WH_MOUSE_LL, Some(mouse), None, 0), SetWindowsHookExW(WH_KEYBOARD_LL, Some(keys), None, 0)];
        if hooks.iter().all(|h| h.is_ok()) {
            let mut m = MSG::default();
            while GetMessageW(&mut m, None, 0, 0).as_bool() {}
        } else {
            STATE.store(DROPPED, SeqCst);
        }
        for h in hooks.into_iter().flatten() {
            let _ = UnhookWindowsHookEx(h);
        }
    });
    let link = link.clone();
    smooth_platform::util::thread("colour", move || {
        let mut last = None;
        loop {
            let state = STATE.load(SeqCst);
            let at = AT.load(SeqCst);
            let (x, y) = ((at >> 32) as i32, at as i32);
            if state == DROPPED {
                link.send(Msg::Picked(None));
                break;
            }
            // What is under a resting pointer may change as well.
            let now = (under(x, y), x, y, state == TAKEN);
            if last != Some(now) {
                last = Some(now);
                link.send(Msg::Picked(last));
            }
            if state == TAKEN {
                break;
            }
            std::thread::sleep(std::time::Duration::from_millis(12));
        }
        STATE.store(IDLE, SeqCst);
    });
}
