#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]
mod acts;
mod app;
mod assistant;
mod chat;
mod clips;
mod documents;
mod desktop;
mod personal;
mod drop;
mod guard;
mod icons;
mod input;
mod interrupt;
mod install;
mod jobs;
mod layout;
mod overlay;
mod pick;
mod render;
mod search;
mod state;
mod surface;
mod take;
mod ui;
mod uia;
mod update;
mod views;
mod watch;
mod win;
mod zuza;

use smooth_platform::{taskbar, util, wins};
use std::time::{Duration, Instant};
use windows::Win32::System::Console::{AttachConsole, ATTACH_PARENT_PROCESS};
use windows::Win32::UI::HiDpi::*;

const HELP: &str = "Anton [option]
  (nothing)     open the local dashboard without taking over the Windows taskbar
  --try         start beside the Windows taskbar: nothing is hidden, no keys are taken
  --desktop     start only the dock and reapply native Windows auto-hide at login
  --home        open the local Anton dashboard in trial mode
  --shell       start with the configured taskbar and shortcut preferences
  --quit        end the running copy
  --restore     bring the Windows taskbar back
  --native-taskbar-state       report native Explorer flags as JSON
  --native-taskbar-set-state N set native flags 0..3; never force-hide Explorer
  --window-state HWND         report one selected window's state as JSON, read-only
  --install     copy to your programs, with a shortcut
  --uninstall   remove that copy
  --version";

/// How long to wait for Explorer where there is nothing else to do.
const PATIENCE: Duration = Duration::from_secs(2);

fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let arg = |i: usize| args.get(i).map_or("", |s| s.as_str());
    let first = arg(0);
    if matches!(first, "--render" | "--help" | "-h" | "/?" | "--version" | "--native-taskbar-state" | "--native-taskbar-set-state" | "--window-state") {
        // A program without a console can still write to the one it was started from.
        let _ = unsafe { AttachConsole(ATTACH_PARENT_PROCESS) };
    }
    let end = |r: windows::core::Result<()>| {
        if let Err(e) = r {
            install::failed(&e);
            std::process::exit(1);
        }
    };
    let _ = unsafe { SetProcessDpiAwarenessContext(DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2) };
    smooth_core::i18n::set_language(util::system_look().language);
    match first {
        "" | "--home" => run(true, true),
        "--try" => run(true, false),
        "--desktop" => {
            // Explorer's documented API can change the live state without persisting
            // StuckRects3. Reapply the requested native preference on each login.
            let waiting = Instant::now();
            while taskbar::native_state().is_none() && waiting.elapsed() < Duration::from_secs(10) {
                std::thread::sleep(Duration::from_millis(200));
            }
            let result = taskbar::set_native_state(3);
            let record = serde_json::json!({
                "version": 1, "mode": "desktop", "invocation_pid": std::process::id(), "time": util::now(),
                "auto_hide_requested": true, "auto_hide_confirmed": result.is_ok_and(|state| state & 1 != 0),
                "native_api_state": result.ok(), "error": result.err(),
            });
            let directory = util::data_dir();
            if std::fs::create_dir_all(&directory).is_ok() {
                let _ = smooth_core::store::save(&directory.join("desktop-startup.json"), &record);
            }
            run(true, false);
        }
        "--shell" => run(false, false),
        "--render" => {
            if let Err(e) = render::run(&args[1..]) {
                eprintln!("{e}");
                std::process::exit(1);
            }
        }
        "--guard" => guard::detach(arg(1).parse().unwrap_or(0)),
        "--watch" => guard::watch(arg(1).parse().unwrap_or(0)),
        "--handover" => update::hand_over(arg(1).parse().unwrap_or(0), arg(2), &args[3.min(args.len())..]),
        "--restore" => taskbar::restore(),
        "--native-taskbar-state" => native_taskbar_result(taskbar::native_state().ok_or("Explorer taskbar was not found")),
        "--native-taskbar-set-state" => native_taskbar_result(arg(1).parse::<u32>().map_err(|_| "State must be an integer from 0 to 3").and_then(taskbar::set_native_state)),
        "--window-state" => {
            let Some(w) = arg(1).parse::<isize>().ok().and_then(wins::observe) else {
                eprintln!("A current native HWND is required; no window was changed");
                std::process::exit(2);
            };
            println!(
                "{}",
                serde_json::json!({"hwnd":w.hwnd,"pid":w.pid,"minimized":w.minimized,"maximized":w.maximized,"visible":w.visible,"foreground":w.foreground,"foreground_hwnd":w.foreground_hwnd,"show_command":w.show_command,"bounds":w.bounds})
            );
        }
        "--quit" => {
            // Come back only when it is gone, so that whatever follows can start a new one.
            if let Some(pid) = win::call(win::Call::Quit) {
                guard::ended(pid, Duration::from_secs(10));
            }
        }
        "--install" => end(install::install()),
        "--uninstall" => end(install::uninstall()),
        "--claude-statusline" => install::claude_line(),
        "--version" => println!("{} {}", smooth_core::APP, env!("CARGO_PKG_VERSION")),
        "--help" | "-h" | "/?" => println!("{HELP}"),
        other => {
            eprintln!("unknown option: {other}\n{HELP}");
            std::process::exit(2);
        }
    }
}

fn native_taskbar_result(result: std::result::Result<u32, &'static str>) {
    match result {
        Ok(state) => println!("{}", serde_json::json!({"state": state, "auto_hide": state & 1 != 0})),
        Err(message) => {
            eprintln!("{message}");
            std::process::exit(1);
        }
    }
}

fn run(trial: bool, home: bool) {
    let since = Instant::now();
    while !guard::alone() {
        // The other copy may be about to end. Then this one takes its place.
        match win::call(if home { win::Call::Home } else { win::Call::Show }) {
            Some(pid) if !guard::ended(pid, Duration::from_millis(1500)) => return,
            _ if since.elapsed() > Duration::from_secs(5) => return,
            _ => std::thread::sleep(Duration::from_millis(50)),
        }
    }
    let var = |k: &str| std::env::var(k).ok();
    let screens = var("SMOOTH_SCREEN").map_or(0, |s| s.split(',').filter_map(|n| n.trim().parse::<u32>().ok()).filter(|n| *n < 32).fold(0, |bits, n| bits | 1 << n));
    let how = app::Run { trial, hands_off: var("SMOOTH_TEST").is_some(), screens, home };
    if !trial {
        // A copy that did not end properly may have left the taskbar hidden.
        taskbar::give_back(PATIENCE);
        guard::start();
    }
    let before = std::panic::take_hook();
    std::panic::set_hook(Box::new(move |p| {
        let text = format!("{} {}\n{p}\n{}\n", smooth_core::APP, env!("CARGO_PKG_VERSION"), std::backtrace::Backtrace::force_capture());
        let _ = std::fs::write(util::data_dir().join("crash.txt"), text);
        before(p);
    }));
    match std::panic::catch_unwind(|| app::start(how)) {
        Ok(Ok(())) => {}
        Ok(Err(e)) => {
            taskbar::give_back(PATIENCE);
            install::failed(&e);
            std::process::exit(1);
        }
        Err(_) => {
            taskbar::give_back(PATIENCE);
            std::process::exit(guard::PANIC as i32);
        }
    }
}
