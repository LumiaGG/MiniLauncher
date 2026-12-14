use super::{send_event, wide, UiEvent};
use std::{
    ptr::null,
    sync::mpsc::{self, Sender},
};
use windows::{
    core::{Interface, BSTR, HRESULT},
    Win32::{
        Foundation::{
            CO_E_OBJNOTCONNECTED, RPC_E_DISCONNECTED, RPC_E_SERVER_DIED, RPC_E_SERVER_DIED_DNE,
        },
        System::{
            Com::{CoCreateInstance, IDispatch, IServiceProvider, CLSCTX_LOCAL_SERVER},
            Variant::VARIANT,
        },
        UI::Shell::{
            IShellBrowser, IShellDispatch2, IShellFolderViewDual, IShellWindows,
            SID_STopLevelBrowser, ShellWindows, SVGIO_BACKGROUND, SWC_DESKTOP, SWFO_NEEDDISPATCH,
        },
    },
};
use windows_sys::Win32::{
    System::Com::*,
    UI::{Shell::*, WindowsAndMessaging::SW_SHOWNORMAL},
};

unsafe fn desktop_shell() -> windows::core::Result<IShellDispatch2> {
    let windows: IShellWindows = CoCreateInstance(&ShellWindows, None, CLSCTX_LOCAL_SERVER)?;
    let empty = VARIANT::default();
    let desktop = windows.FindWindowSW(&empty, &empty, SWC_DESKTOP, &mut 0, SWFO_NEEDDISPATCH)?;
    let services: IServiceProvider = desktop.cast()?;
    let browser: IShellBrowser = services.QueryService(&SID_STopLevelBrowser)?;
    // The desktop view exposes its background automation object as IDispatch.
    let background: IDispatch = browser
        .QueryActiveShellView()?
        .GetItemObject(SVGIO_BACKGROUND)?;
    let view: IShellFolderViewDual = background.cast()?;
    view.Application()?.cast()
}

pub enum Task {
    Paste {
        target: super::paste::Target,
        generation: u64,
        latest: std::sync::Arc<std::sync::atomic::AtomicU64>,
        launcher: usize,
    },
    Open {
        target: String,
        verb: String,
        arguments: Option<String>,
    },
    Launch {
        executable: String,
        args: Vec<String>,
    },
}

pub fn start(events: Sender<UiEvent>, hwnd: usize) -> Sender<(u64, Task)> {
    let (sender, receiver) = mpsc::channel::<(u64, Task)>();
    std::thread::spawn(move || unsafe {
        let initialized = CoInitializeEx(null(), COINIT_APARTMENTTHREADED as u32);
        let mut shell = None;
        if initialized >= 0 {
            shell = desktop_shell().ok();
        }
        while let Ok((id, task)) = receiver.recv() {
            let result = if initialized < 0 {
                Err(format!("无法初始化启动线程：0x{:08X}", initialized as u32))
            } else {
                match task {
                    Task::Paste {
                        target,
                        generation,
                        latest,
                        launcher,
                    } => super::paste::run(target, generation, &latest, launcher),
                    Task::Launch { executable, args } => super::launch_program(&executable, &args),
                    Task::Open {
                        target,
                        verb,
                        arguments,
                    } => open(&mut shell, &target, &verb, arguments.as_deref()),
                }
            };
            send_event(&events, hwnd, UiEvent::Launched { id, result });
        }
        if initialized >= 0 {
            drop(shell);
            CoUninitialize();
        }
    });
    sender
}

unsafe fn open(
    cached_shell: &mut Option<IShellDispatch2>,
    target: &str,
    verb: &str,
    arguments: Option<&str>,
) -> Result<(), String> {
    let target = mini_launcher::windows_path::shell_target(target);
    let target = target.as_ref();
    // Execute inside the desktop Shell so new apps are outside the launcher's process tree.
    if verb == "open" {
        // Win32 RPC statuses wrapped as HRESULTs by the COM proxy.
        const SERVER_UNAVAILABLE: HRESULT = HRESULT::from_win32(1722);
        const CALL_FAILED: HRESULT = HRESULT::from_win32(1726);
        const CALL_FAILED_DNE: HRESULT = HRESULT::from_win32(1727);
        let mut retry = true;
        loop {
            if cached_shell.is_none() {
                *cached_shell = desktop_shell().ok();
            }
            let Some(shell) = cached_shell.as_ref() else {
                break;
            };
            let directory = std::env::current_dir()
                .ok()
                .and_then(|path| path.to_str().map(VARIANT::from))
                .unwrap_or_default();
            let Err(error) = shell.ShellExecute(
                &BSTR::from(target),
                &arguments.map(VARIANT::from).unwrap_or_default(),
                &directory,
                &VARIANT::from(verb),
                &VARIANT::from(SW_SHOWNORMAL),
            ) else {
                return Ok(());
            };
            let code = error.code();
            let safe_to_retry = matches!(
                code,
                CO_E_OBJNOTCONNECTED
                    | RPC_E_DISCONNECTED
                    | RPC_E_SERVER_DIED_DNE
                    | SERVER_UNAVAILABLE
                    | CALL_FAILED_DNE
            );
            if safe_to_retry || matches!(code, RPC_E_SERVER_DIED | CALL_FAILED) {
                *cached_shell = None;
            }
            // An ambiguous mid-call failure may already have launched the app.
            if !safe_to_retry {
                return Err(error.to_string());
            }
            if !retry {
                break;
            }
            retry = false;
        }
    }

    let target = wide(&target);
    let verb = wide(&verb);
    let arguments = arguments.map(|value| wide(&value));
    let mut info: SHELLEXECUTEINFOW = std::mem::zeroed();
    info.cbSize = std::mem::size_of::<SHELLEXECUTEINFOW>() as u32;
    // Finish Shell dispatch on this COM thread; suppress generic Shell error dialogs.
    info.fMask = SEE_MASK_NOASYNC | SEE_MASK_FLAG_NO_UI;
    info.lpVerb = verb.as_ptr();
    info.lpFile = target.as_ptr();
    info.lpParameters = arguments.as_ref().map_or(null(), |value| value.as_ptr());
    info.nShow = SW_SHOWNORMAL;
    if ShellExecuteExW(&mut info) != 0 {
        Ok(())
    } else {
        Err(std::io::Error::last_os_error().to_string())
    }
}
