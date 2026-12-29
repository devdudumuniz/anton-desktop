//! Low-frequency native desktop cards. No shell injection or topmost windows.
//! Painting reads snapshots on the UI thread. Only public feeds run on the worker.
use crate::state::State;
use smooth_core::store;
use smooth_platform::{
    bulletin::{self, Item},
    util,
};
use std::{
    cell::RefCell,
    collections::HashMap,
    sync::mpsc::{self, Receiver},
};
use windows::{
    core::{w, HSTRING},
    Win32::{
        Foundation::*,
        Graphics::Gdi::*,
        System::LibraryLoader::GetModuleHandleW,
        UI::{HiDpi::GetDpiForWindow, WindowsAndMessaging::*},
    },
};

const TITLES: [&str; 4] = ["CPU e memória", "Equipe digital", "Notícias", "Editais de tecnologia"];
const CLASS: windows::core::PCWSTR = w!("AntonDesktopCard");
const HEIGHT: [i32; 4] = [104, 110, 170, 170];
const BG: u32 = 0x201b19;
const INK: u32 = 0xfffafa;
const DIM: u32 = 0xc5bdb8;
const ACCENT: u32 = 0xfbbd94;

#[derive(Default)]
pub struct Event {
    pub open: bool,
    pub closed: [bool; 4],
}
#[derive(Default)]
pub struct Desktop {
    handles: [Option<HWND>; 4],
    requested: [bool; 2],
    next: i64,
    incoming: Option<Receiver<(Vec<Item>, Vec<Item>)>>,
    last: [i64; 2],
    feeds: [Vec<Item>; 2],
    stale: [bool; 2],
    cycles: u8,
}
impl Drop for Desktop {
    fn drop(&mut self) {
        for h in self.handles.iter().flatten() {
            unsafe {
                let _ = DestroyWindow(*h);
            }
        }
    }
}
#[derive(Default)]
struct Card {
    kind: usize,
    rows: Vec<(String, String, String)>,
    percent: [Option<u8>; 2],
    footer: String,
    index: usize,
    close: bool,
    open: bool,
    proof: bool,
}
thread_local! {static CARDS:RefCell<HashMap<isize,Card>>=RefCell::new(HashMap::new());}

fn flags(s: &State) -> [bool; 4] {
    let h = &s.cfg.home;
    [h.desktop_resources, h.desktop_agents, h.desktop_news, h.desktop_bids]
}
pub fn enabled(s: &State) -> bool {
    flags(s).into_iter().any(|v| v)
}
fn cache(i: usize) -> std::path::PathBuf {
    util::data_dir().join(if i == 0 { "headlines.json" } else { "opportunities.json" })
}
fn position(i: usize) -> std::path::PathBuf {
    util::data_dir().join(format!("desktop-card-{i}.json"))
}

impl Desktop {
    fn refresh(&mut self, wanted: [bool; 2]) {
        let now = util::now();
        if self.requested != wanted {
            for i in 0..2 {
                if wanted[i] && !self.requested[i] && self.feeds[i].is_empty() && cache(i).metadata().is_ok_and(|m| m.len() <= 256 * 1024) {
                    let (time, mut items): (i64, Vec<Item>) = store::load(&cache(i));
                    if time <= now && now - time < 86400 {
                        items.retain(|it| bulletin::safe_url(&it.url));
                        self.last[i] = time;
                        self.feeds[i] = items;
                        self.stale[i] = true;
                    }
                }
            }
            self.requested = wanted;
            self.next = 0;
        }
        if let Some(rx) = &self.incoming {
            match rx.try_recv() {
                Ok((news, bids)) => {
                    self.incoming = None;
                    for (i, list) in [news, bids].into_iter().enumerate() {
                        if !wanted[i] {
                            continue;
                        }
                        self.stale[i] = list.is_empty();
                        if !list.is_empty() {
                            let _ = store::save(&cache(i), &(now, &list));
                            self.feeds[i] = list;
                            self.last[i] = now;
                        }
                    }
                }
                Err(mpsc::TryRecvError::Disconnected) => self.incoming = None,
                _ => {}
            }
        }
        if wanted.contains(&true) && now >= self.next && self.incoming.is_none() {
            self.next = now + 1800;
            let (tx, rx) = mpsc::channel();
            self.incoming = Some(rx);
            let _ = std::thread::Builder::new().name("anton-feeds".into()).spawn(move || {
                let _ = tx.send(bulletin::fetch(wanted[0], wanted[1]));
            });
        }
    }
    pub fn update(&mut self, s: &State, visible: bool) -> Event {
        self.cycles = self.cycles.saturating_add(1);
        let verify = self.cycles >= 5 && self.cycles <= 45 && std::env::var_os("ANTON_WIDGET_PROOF").as_deref() == Some(std::ffi::OsStr::new("1"));
        let mut event = Event::default();
        let flags = flags(s);
        if visible {
            self.refresh([flags[2], flags[3]]);
        }
        for i in 0..4 {
            if !flags[i] || !visible {
                if let Some(h) = self.handles[i].take() {
                    unsafe {
                        let _ = DestroyWindow(h);
                    }
                }
                continue;
            }
            if self.handles[i].is_none() {
                self.handles[i] = unsafe { create(i) };
            }
            let Some(h) = self.handles[i] else { continue };
            let changed = CARDS.with_borrow_mut(|cards| {
                let Some(c) = cards.get_mut(&(h.0 as isize)) else { return false };
                event.closed[i] = c.close;
                event.open |= std::mem::take(&mut c.open);
                // One frame per widget, only during an explicit local acceptance run.
                // Give the bounded session scan time to recover long-running
                // turns before saving the single agents frame for acceptance.
                let capture = verify && (self.cycles == 45 || (c.kind != 1 && matches!(self.cycles, 5 | 20)));
                if capture {
                    c.proof = true;
                }
                let mut rows = vec![];
                let mut percent = [None, None];
                let footer = match i {
                    0 => {
                        let t = &s.stats;
                        if t.cpu_valid {
                            percent[0] = Some((100.0 * t.cpu).round().clamp(0., 100.) as u8);
                        }
                        if t.mem_total > 0 {
                            percent[1] = Some(((100. * t.mem_used as f64 / t.mem_total as f64).round() as u8).min(100));
                        }
                        String::new()
                    }
                    1 => {
                        let active = s.agent_sessions.sessions.iter().filter(|t| t.status.running()).count();
                        let waiting = s.agent_sessions.sessions.iter().filter(|t| t.status.waiting()).count();
                        let pending = s.team.tasks.iter().filter(|t| t.status != smooth_core::team::Status::Completed).count();
                        let mut totals = vec![];
                        if s.cfg.home.sessions {
                            totals.push(format!("Sessões ativas   {active}"));
                        }
                        if s.cfg.ai.team_tasks {
                            totals.push(format!("Pendências   {pending}"));
                        }
                        rows.push((totals.join("     ·     "), String::new(), String::new()));
                        if s.cfg.home.sessions {
                            let mut labels = vec![];
                            for session in &s.agent_sessions.sessions {
                                let name = session.provider.name();
                                if session.status.running() && !labels.contains(&name) {
                                    labels.push(name);
                                }
                            }
                            if waiting > 0 {
                                let prefix = if labels.is_empty() { String::new() } else { format!("{}   ·   ", labels.join(" / ")) };
                                format!("{prefix}Aguardando   {waiting}")
                            } else if labels.is_empty() {
                                "Sem sessões ativas confirmadas".into()
                            } else {
                                labels.join("   /   ")
                            }
                        } else {
                            "Painel de agentes".into()
                        }
                    }
                    _ => {
                        let k = i - 2;
                        for it in &self.feeds[k] {
                            rows.push((it.title.clone(), format!("{}   ·   {}", it.source, it.details), it.url.clone()));
                        }
                        if rows.is_empty() {
                            if self.incoming.is_some() {
                                "Buscando publicações…".into()
                            } else {
                                "Sem dados confirmados nesta consulta".into()
                            }
                        } else {
                            let stamp = util::to_local(self.last[k]).rem_euclid(86400);
                            format!("{}{:02}:{:02}", if self.stale[k] { "Cache  " } else { "Atualizado  " }, stamp / 3600, stamp / 60 % 60)
                        }
                    }
                };
                if !capture && c.percent == percent && c.rows == rows && c.footer == footer {
                    return false;
                }
                c.percent = percent;
                c.rows = rows;
                c.footer = footer;
                c.index = c.index.min(c.rows.len().saturating_sub(1));
                true
            });
            if changed {
                unsafe {
                    let _ = InvalidateRect(Some(h), None, false);
                }
            }
        }
        event
    }
}

unsafe fn create(kind: usize) -> Option<HWND> {
    let instance = GetModuleHandleW(None).ok()?;
    let wc = WNDCLASSW { lpfnWndProc: Some(proc), hInstance: instance.into(), lpszClassName: CLASS, hCursor: LoadCursorW(None, IDC_ARROW).ok()?, ..Default::default() };
    RegisterClassW(&wc);
    let mut work = RECT::default();
    SystemParametersInfoW(SPI_GETWORKAREA, 0, Some((&mut work as *mut RECT).cast()), SYSTEM_PARAMETERS_INFO_UPDATE_FLAGS(0)).ok()?;
    let unit = windows::Win32::UI::HiDpi::GetDpiForSystem().max(96) as i32;
    let px = |v: i32| v * unit / 96;
    let mut top = 24;
    let mut col = 0;
    for &row in &HEIGHT[..=kind] {
        if top > 24 && px(top + row + 52) > work.bottom - work.top {
            top = 24;
            col += 1;
        }
        top += row + 10;
    }
    let (mut x, mut y, mut width, mut height) = (work.right - px(358 + col * 344), work.top + px(top - HEIGHT[kind] - 10), px(334), px(HEIGHT[kind]));
    if position(kind).is_file() {
        let [sx, sy, sw, sh]: [i32; 4] = store::load(&position(kind));
        if (245..=2200).contains(&sw) && (80..=1400).contains(&sh) {
            let mut monitor = MONITORINFO { cbSize: std::mem::size_of::<MONITORINFO>() as u32, ..Default::default() };
            let h = MonitorFromPoint(POINT { x: sx, y: sy }, MONITOR_DEFAULTTONULL);
            if !h.is_invalid() && GetMonitorInfoW(h, &mut monitor).as_bool() {
                work = monitor.rcWork;
                (x, y, width, height) = (sx, sy, sw, sh);
            }
        }
    }
    width = width.min(work.right - work.left);
    height = height.min(work.bottom - work.top);
    x = x.clamp(work.left, (work.right - width).max(work.left));
    y = y.clamp(work.top, (work.bottom - height - px(52)).max(work.top));
    let name = HSTRING::from(format!("Anton · {}", TITLES[kind]));
    let h = CreateWindowExW(WS_EX_TOOLWINDOW | WS_EX_NOACTIVATE, CLASS, &name, WS_POPUP | WS_THICKFRAME, x, y, width, height, None, None, Some(instance.into()), None).ok()?;
    CARDS.with_borrow_mut(|cards| {
        cards.insert(h.0 as isize, Card { kind, ..Default::default() });
    });
    let _ = SetWindowPos(h, Some(HWND_BOTTOM), 0, 0, 0, 0, SWP_NOSIZE | SWP_NOMOVE | SWP_NOACTIVATE | SWP_SHOWWINDOW);
    Some(h)
}

unsafe extern "system" fn proc(h: HWND, m: u32, w: WPARAM, l: LPARAM) -> LRESULT {
    let key = h.0 as isize;
    let dpi = GetDpiForWindow(h).max(96) as i32;
    let px = |v: i32| v * dpi / 96;
    let mut area = RECT::default();
    let _ = GetWindowRect(h, &mut area);
    let width = area.right - area.left;
    let height = area.bottom - area.top;
    let x = l.0 as i16 as i32;
    let y = (l.0 >> 16) as i16 as i32;
    match m {
        WM_ERASEBKGND => return LRESULT(1),
        WM_NCCALCSIZE => return LRESULT(0),
        WM_MOUSEACTIVATE => return LRESULT(MA_NOACTIVATE as isize),
        WM_NCHITTEST => {
            let (x, y) = (x - area.left, y - area.top);
            let edge = px(6);
            let hit = match (x < edge, x > width - edge, y < edge, y > height - edge) {
                (true, _, true, _) => HTTOPLEFT,
                (_, true, true, _) => HTTOPRIGHT,
                (true, _, _, true) => HTBOTTOMLEFT,
                (_, true, _, true) => HTBOTTOMRIGHT,
                (true, _, _, _) => HTLEFT,
                (_, true, _, _) => HTRIGHT,
                (_, _, true, _) => HTTOP,
                (_, _, _, true) => HTBOTTOM,
                _ if y < px(36) && x < width - px(42) => HTCAPTION,
                _ => HTCLIENT,
            };
            return LRESULT(hit as isize);
        }
        WM_GETMINMAXINFO => {
            let k = CARDS.with_borrow(|a| a.get(&key).map(|c| c.kind).unwrap_or(0));
            let info = &mut *(l.0 as *mut MINMAXINFO);
            info.ptMinTrackSize = POINT { x: px(265), y: px(HEIGHT[k]) };
            info.ptMaxTrackSize = POINT { x: px(760), y: px(HEIGHT[k] + 135) };
            return LRESULT(0);
        }
        WM_SIZE => {
            let r = px(32);
            if width > 0 && height > 0 {
                let region = CreateRoundRectRgn(0, 0, width + 1, height + 1, r, r);
                if SetWindowRgn(h, Some(region), true) == 0 {
                    let _ = DeleteObject(region.into());
                }
                let _ = InvalidateRect(Some(h), None, false);
            }
        }
        WM_EXITSIZEMOVE => {
            if let Some(k) = CARDS.with_borrow(|a| a.get(&key).map(|c| c.kind)) {
                let _ = store::save(&position(k), &[area.left, area.top, width, height]);
                let _ = SetWindowPos(h, Some(HWND_BOTTOM), 0, 0, 0, 0, SWP_NOMOVE | SWP_NOSIZE | SWP_NOACTIVATE);
            }
        }
        WM_LBUTTONUP | WM_MOUSEWHEEL | WM_CLOSE => {
            let url = CARDS.with_borrow_mut(|a| {
                let c = a.get_mut(&key)?;
                let n = c.rows.len();
                if m == WM_CLOSE || m == WM_LBUTTONUP && y < px(36) && x >= width - px(42) {
                    c.close = true;
                } else if c.kind >= 2 && n > 0 {
                    if m == WM_MOUSEWHEEL || y >= height - px(38) {
                        let back = if m == WM_MOUSEWHEEL { (w.0 >> 16) as i16 > 0 } else { x < width - px(44) };
                        c.index = if back { (c.index + n - 1) % n } else { (c.index + 1) % n };
                    } else if y >= px(36) {
                        return Some(c.rows.get(c.index)?.2.clone());
                    }
                } else if c.kind == 1 && m == WM_LBUTTONUP {
                    c.open = true;
                }
                None
            });
            if let Some(url) = url.filter(|s| bulletin::safe_url(s)) {
                util::open(&url);
            }
            let _ = InvalidateRect(Some(h), None, false);
            return LRESULT(0);
        }
        WM_PAINT => {
            let mut ps = PAINTSTRUCT::default();
            let dc = BeginPaint(h, &mut ps);
            if width > 0 && height > 0 && !dc.is_invalid() {
                let mem = CreateCompatibleDC(Some(dc));
                let bmp = CreateCompatibleBitmap(dc, width, height);
                if !mem.is_invalid() && !bmp.is_invalid() {
                    let old = SelectObject(mem, bmp.into());
                    CARDS.with_borrow(|a| {
                        if let Some(c) = a.get(&key) {
                            paint(mem, c, width, height, dpi);
                        }
                    });
                    let painted = BitBlt(dc, 0, 0, width, height, Some(mem), 0, 0, SRCCOPY).is_ok();
                    SelectObject(mem, old);
                    let proof = CARDS.with_borrow_mut(|cards| {
                        let c = cards.get_mut(&key)?;
                        if !std::mem::take(&mut c.proof) || !painted || (c.kind >= 2 && c.rows.is_empty()) {
                            return None;
                        }
                        Some((c.kind, c.rows.len()))
                    });
                    if let Some((kind, count)) = proof {
                        // Read only the app's own just-painted bitmap. Never read desktop pixels.
                        let pid = std::process::id();
                        let dir = util::data_dir().join(format!("widget-proof-{pid}"));
                        let file = dir.join(format!("{kind}.png"));
                        if !file.exists() && std::fs::create_dir_all(&dir).is_ok() {
                            if let Some(mut pixels) = smooth_platform::image::from_hbitmap(bmp) {
                                for px in pixels.bgra.chunks_exact_mut(4) {
                                    px[3] = 255;
                                }
                                if smooth_platform::image::save_png(&file, &pixels).is_ok() {
                                    let info = serde_json::json!({
                                        "title": TITLES[kind], "pid": pid, "hwnd": key, "dpi": dpi,
                                        "visible": IsWindowVisible(h).as_bool(), "items": count, "painted_at": util::now(),
                                        "bounds":[area.left, area.top, area.right, area.bottom]
                                    });
                                    let _ = store::save(&file.with_extension("json"), &info);
                                }
                            }
                        }
                    }
                }
                let _ = DeleteObject(bmp.into());
                let _ = DeleteDC(mem);
            }
            let _ = EndPaint(h, &ps);
            return LRESULT(0);
        }
        WM_NCDESTROY => {
            CARDS.with_borrow_mut(|a| {
                a.remove(&key);
            });
        }
        _ => {}
    }
    DefWindowProcW(h, m, w, l)
}

unsafe fn paint(dc: HDC, c: &Card, width: i32, height: i32, dpi: i32) {
    let px = |v: i32| v * dpi / 96;
    let w = width * 96 / dpi;
    let h = height * 96 / dpi;
    let fill = |x, y, right, bottom, color| {
        let brush = CreateSolidBrush(COLORREF(color));
        FillRect(dc, &RECT { left: px(x), top: px(y), right: px(right), bottom: px(bottom) }, brush);
        let _ = DeleteObject(brush.into());
    };
    let text = |s: &str, x, y, right, bottom, size, bold, color, wrap| {
        let font = CreateFontW(-px(size), 0, 0, 0, if bold { 600 } else { 400 }, 0, 0, 0, DEFAULT_CHARSET, OUT_DEFAULT_PRECIS, CLIP_DEFAULT_PRECIS, CLEARTYPE_QUALITY, 0, w!("Segoe UI"));
        let prev = SelectObject(dc, font.into());
        SetTextColor(dc, COLORREF(color));
        let mut buf: Vec<u16> = s.encode_utf16().collect();
        let mut area = RECT { left: px(x), top: px(y), right: px(right), bottom: px(bottom) };
        let flags = if wrap { DT_WORDBREAK | DT_EDITCONTROL } else { DT_SINGLELINE | DT_VCENTER };
        DrawTextW(dc, &mut buf, &mut area, DT_END_ELLIPSIS | DT_NOPREFIX | flags);
        SelectObject(dc, prev);
        let _ = DeleteObject(font.into());
    };
    SetBkMode(dc, TRANSPARENT);
    fill(0, 0, w + 2, h + 2, BG);
    let accent = [ACCENT, 0xdeeda4, 0xffcdb8, 0x88caff][c.kind];
    fill(17, 15, 20, 29, accent);
    text(TITLES[c.kind], 29, 7, w - 44, 36, 14, true, INK, false);
    text("×", w - 29, 5, w - 7, 35, 18, false, DIM, false);
    if c.kind == 0 {
        for (i, label) in ["CPU", "RAM"].into_iter().enumerate() {
            let x = 17 + (w - 16) / 2 * i as i32;
            let len = (w - 52) / 2;
            let val = c.percent[i].map_or_else(|| "—".into(), |v| format!("{v}%"));
            text(label, x, 41, x + 44, h - 32, 12, true, DIM, false);
            text(&val, x + 43, 39, x + len, h - 31, 22, true, INK, false);
            fill(x, h - 23, x + len, h - 18, 0x443e3a);
            if let Some(v) = c.percent[i] {
                fill(x, h - 23, x + len * v as i32 / 100, h - 18, if i == 0 { ACCENT } else { 0xadebbe });
            }
        }
    } else if c.kind == 1 {
        if let Some((totals, _, _)) = c.rows.first() {
            text(totals, 17, 41, w - 14, h - 42, 14, true, INK, false);
        }
        text(&c.footer, 17, h - 40, w - 15, h - 11, 13, false, accent, false);
    } else {
        if let Some((title, details, _)) = c.rows.get(c.index) {
            text(title, 17, 42, w - 16, h - 73, 15, true, INK, true);
            text(details, 17, h - 73, w - 16, h - 38, 12, false, DIM, true);
            text(&format!("{} / {}", c.index + 1, c.rows.len()), w - 127, h - 35, w - 74, h - 7, 12, true, accent, false);
            text("‹", w - 63, h - 39, w - 38, h - 5, 23, false, INK, false);
            text("›", w - 32, h - 39, w - 9, h - 5, 23, false, INK, false);
            text(&c.footer, 17, h - 35, w - 132, h - 7, 12, false, DIM, false);
        } else {
            text(&c.footer, 17, 50, w - 17, h - 12, 14, false, DIM, true);
        }
    }
}
