// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 Chase Fiore

//! WebView2.

use tauri::{AppHandle, Manager, Url, WebviewWindow};
use webview2_com::Microsoft::Web::WebView2::Win32::*;
use webview2_com::{
    AcceleratorKeyPressedEventHandler, BasicAuthenticationRequestedEventHandler,
    ContentLoadingEventHandler, NavigationStartingEventHandler, NewWindowRequestedEventHandler,
    ProcessFailedEventHandler, ScriptDialogOpeningEventHandler, SourceChangedEventHandler,
    WebResourceRequestedEventHandler, WindowCloseRequestedEventHandler, take_pwstr,
};
use windows::Win32::Foundation::{CloseHandle, HWND};
use windows::Win32::System::Com::{
    COINIT_APARTMENTTHREADED, COINIT_DISABLE_OLE1DDE, CoInitializeEx,
};
use windows::Win32::System::ProcessStatus::{GetProcessMemoryInfo, PROCESS_MEMORY_COUNTERS};
use windows::Win32::System::SystemInformation::{GlobalMemoryStatusEx, MEMORYSTATUSEX};
use windows::Win32::System::Threading::{
    BELOW_NORMAL_PRIORITY_CLASS, OpenProcess, PROCESS_QUERY_LIMITED_INFORMATION,
    PROCESS_SET_INFORMATION, PROCESS_TERMINATE, SetPriorityClass, TerminateProcess,
};
use windows::Win32::UI::Input::KeyboardAndMouse::{
    GetKeyState, VIRTUAL_KEY, VK_ADD, VK_CONTROL, VK_F11, VK_MENU, VK_OEM_MINUS, VK_OEM_PLUS,
    VK_SHIFT, VK_SUBTRACT,
};
use windows::Win32::UI::WindowsAndMessaging::{
    IDYES, MB_DEFBUTTON2, MB_ICONQUESTION, MB_YESNO, MessageBoxW,
};
use windows::core::{BOOL, HSTRING, Interface, PWSTR, Result, w};

use super::{Answer, BY_US, ENDLESS, Question, Told, an_end, heavy};
use crate::{note, shell};

/// Before a page's own scripts, for what WebView2 has no setting: no printing, no closing of the
/// window, no box to choose a file. A page may find its way around them, and is then answered by the
/// system's own box, or for the closing by a new window ([`Told::Gone`]).
pub const FIRST: &str = "for (const n of ['print', 'close']) \
    Object.defineProperty(window, n, { value: () => {} }); \
    { const file = (e) => e instanceof HTMLInputElement && e.type === 'file'; \
    for (const n of ['click', 'showPicker']) { \
      const does = HTMLInputElement.prototype[n] ?? HTMLElement.prototype[n]; \
      Object.defineProperty(HTMLInputElement.prototype, n, { value() { if (!file(this)) return does.call(this); } }); } \
    addEventListener('click', (e) => { if (e.composedPath().some(file)) e.preventDefault(); }, true); }";

/// Sets up the web view of a window just made, before any engine's page is in it.
pub fn set_up(window: &WebviewWindow) -> tauri::Result<()> {
    let app = window.app_handle().clone();
    window.with_webview(move |w| {
        // SAFETY: Tauri gives the live controller, on the thread that made it.
        let done = unsafe {
            let controller = w.controller();
            controller
                .CoreWebView2()
                .and_then(|v| hear(&v, &w.environment(), &app))
                .and_then(|()| hear_keys(&controller, &app))
        };
        shell::told(
            &app,
            match done {
                Ok(()) => Told::Ruled,
                Err(e) => {
                    note!("the web engine takes no rules: {e}");
                    Told::Unruled
                }
            },
        );
    })
}

/// # Safety
///
/// `view` is alive, and this its thread.
unsafe fn hear(
    view: &ICoreWebView2,
    environment: &ICoreWebView2Environment,
    app: &AppHandle,
) -> Result<()> {
    let mut token = 0;
    // SAFETY: each call is to the live web view on its own thread; the texts live through theirs.
    unsafe {
        // First, whatever becomes of the rest.
        let to = app.clone();
        view.add_ProcessFailed(
            &ProcessFailedEventHandler::create(Box::new(move |_, args| {
                let Some(args) = args else { return Ok(()) };
                let mut kind = COREWEBVIEW2_PROCESS_FAILED_KIND::default();
                args.ProcessFailedKind(&mut kind)?;
                match kind {
                    COREWEBVIEW2_PROCESS_FAILED_KIND_BROWSER_PROCESS_EXITED => {
                        shell::told(&to, Told::Gone)
                    }
                    COREWEBVIEW2_PROCESS_FAILED_KIND_RENDER_PROCESS_EXITED => {
                        shell::told(&to, an_end())
                    }
                    // The others are started again by the web engine itself.
                    _ => {}
                }
                Ok(())
            })),
            &mut token,
        )?;
        // wry has destroyed the web view's window by now.
        let to = app.clone();
        view.add_WindowCloseRequested(
            &WindowCloseRequestedEventHandler::create(Box::new(move |_, _| {
                shell::told(&to, Told::Gone);
                Ok(())
            })),
            &mut token,
        )?;

        let settings = view.Settings()?;
        // window.chrome.webview.postMessage, which window.ipc stands on.
        settings.SetIsWebMessageEnabled(false)?;
        settings.SetAreDefaultScriptDialogsEnabled(false)?;
        // Requests to the program's own addresses: none to ipc:, and of the app's own page only
        // what a page is made of, so that no text can be sent there.
        // Taken out by the very words wry has put in.
        let own = HSTRING::from("http://tauri.localhost/*");
        for of in [
            &HSTRING::from("http://ipc.*"),
            &HSTRING::from("http://tauri.*"),
        ] {
            match view.cast::<ICoreWebView2_22>() {
                Ok(v) => v.RemoveWebResourceRequestedFilterWithRequestSourceKinds(
                    of,
                    COREWEBVIEW2_WEB_RESOURCE_CONTEXT_ALL,
                    COREWEBVIEW2_WEB_RESOURCE_REQUEST_SOURCE_KINDS_ALL,
                )?,
                Err(_) => view
                    .RemoveWebResourceRequestedFilter(of, COREWEBVIEW2_WEB_RESOURCE_CONTEXT_ALL)?,
            }
        }
        for part in [
            COREWEBVIEW2_WEB_RESOURCE_CONTEXT_DOCUMENT,
            COREWEBVIEW2_WEB_RESOURCE_CONTEXT_STYLESHEET,
            COREWEBVIEW2_WEB_RESOURCE_CONTEXT_SCRIPT,
            COREWEBVIEW2_WEB_RESOURCE_CONTEXT_IMAGE,
        ] {
            view.AddWebResourceRequestedFilter(&own, part)?;
        }

        // No dialog is an engine's page's: it could say what it likes, again and again. A question
        // before it goes is answered yes.
        view.add_ScriptDialogOpening(
            &ScriptDialogOpeningEventHandler::create(Box::new(|_, args| {
                let Some(args) = args else { return Ok(()) };
                let mut kind = COREWEBVIEW2_SCRIPT_DIALOG_KIND::default();
                args.Kind(&mut kind)?;
                if kind == COREWEBVIEW2_SCRIPT_DIALOG_KIND_BEFOREUNLOAD {
                    args.Accept()?;
                }
                Ok(())
            })),
            &mut token,
        )?;
        // Nor a box for a password, in which the engine's server puts words of its own.
        view.cast::<ICoreWebView2_10>()?
            .add_BasicAuthenticationRequested(
                &BasicAuthenticationRequestedEventHandler::create(Box::new(|_, args| {
                    args.map_or(Ok(()), |a| a.SetCancel(true))
                })),
                &mut token,
            )?;
        // Besides wry's, which asks shell::went whether the window goes there.
        let to = app.clone();
        view.add_NavigationStarting(
            &NavigationStartingEventHandler::create(Box::new(move |_, args| {
                let Some(args) = args else { return Ok(()) };
                let Some(url) = address(|v| args.Uri(v)) else {
                    return Ok(());
                };
                if url.as_str().len() > ENDLESS {
                    args.SetCancel(true)?;
                    shell::told(&to, Told::Floods);
                } else if yes(|v| args.IsUserInitiated(v)) {
                    // Which is no word on a press: it is so of a page's own way elsewhere too. The
                    // mouse and the keys go to the web engine's process, not to this one.
                    shell::go_out(&to, &url, false);
                }
                Ok(())
            })),
            &mut token,
        )?;
        let to = app.clone();
        // history.replaceState and pushState too give this program an address each.
        view.add_SourceChanged(
            &SourceChangedEventHandler::create(Box::new(move |view, _| {
                let url = view.and_then(|v| address(|u| v.Source(u)));
                if url.is_some_and(|u| u.as_str().len() > ENDLESS) {
                    shell::told(&to, Told::Floods);
                }
                Ok(())
            })),
            &mut token,
        )?;
        let to = app.clone();
        view.add_NewWindowRequested(
            &NewWindowRequestedEventHandler::create(Box::new(move |_, args| {
                if let Some(args) = args
                    && yes(|v| args.IsUserInitiated(v))
                    && let Some(url) = address(|v| args.Uri(v))
                {
                    shell::go_out(&to, &url, false);
                }
                Ok(())
            })),
            &mut token,
        )?;
        // Frames, of which wry says nothing: refused, and never handed on.
        let to = app.clone();
        view.add_FrameNavigationStarting(
            &NavigationStartingEventHandler::create(Box::new(move |_, args| {
                if let Some(args) = args {
                    let stays =
                        address(|v| args.Uri(v)).is_some_and(|u| shell::frame_stays(&to, &u));
                    args.SetCancel(!stays)?;
                }
                Ok(())
            })),
            &mut token,
        )?;
        // The request for such a frame has left by the time that is heard, so it is answered here in
        // the place of its server.
        let every = HSTRING::from("*");
        match view.cast::<ICoreWebView2_22>() {
            Ok(v) => v.AddWebResourceRequestedFilterWithRequestSourceKinds(
                &every,
                COREWEBVIEW2_WEB_RESOURCE_CONTEXT_DOCUMENT,
                COREWEBVIEW2_WEB_RESOURCE_REQUEST_SOURCE_KINDS_ALL,
            )?,
            Err(_) => view.AddWebResourceRequestedFilter(
                &every,
                COREWEBVIEW2_WEB_RESOURCE_CONTEXT_DOCUMENT,
            )?,
        }
        let to = app.clone();
        let environment = environment.clone();
        view.add_WebResourceRequested(
            &WebResourceRequestedEventHandler::create(Box::new(move |_, args| {
                let Some(args) = args else { return Ok(()) };
                let mut part = COREWEBVIEW2_WEB_RESOURCE_CONTEXT::default();
                args.ResourceContext(&mut part)?;
                let request = args.Request()?;
                let url = address(|v| request.Uri(v));
                // The app's own page is wry's to answer.
                let own = |u: &Url| u.host_str() == Some("tauri.localhost");
                if part != COREWEBVIEW2_WEB_RESOURCE_CONTEXT_DOCUMENT
                    || url.is_some_and(|u| own(&u) || shell::frame_stays(&to, &u))
                {
                    return Ok(());
                }
                let refused =
                    environment.CreateWebResourceResponse(None, 403, w!("Refused"), w!(""))?;
                args.SetResponse(&refused)
            })),
            &mut token,
        )?;
        let to = app.clone();
        view.add_ContentLoading(
            &ContentLoadingEventHandler::create(Box::new(move |view, args| {
                if let (Some(view), Some(args)) = (view, args)
                    && yes(|v| args.IsErrorPage(v))
                    && let Some(url) = address(|v| view.Source(v))
                {
                    shell::told(&to, Told::Failed(url));
                }
                Ok(())
            })),
            &mut token,
        )?;
    }
    Ok(())
}

/// The menus' shortcuts, while the page has the keyboard: then they go to the web engine's process,
/// and the window's menu bar hears nothing of them.
///
/// # Safety
///
/// `controller` is alive, and this its thread.
unsafe fn hear_keys(controller: &ICoreWebView2Controller, app: &AppHandle) -> Result<()> {
    let mut token = 0;
    let app = app.clone();
    // SAFETY: a call to the live controller on its own thread.
    unsafe {
        controller.add_AcceleratorKeyPressed(
            &AcceleratorKeyPressedEventHandler::create(Box::new(move |_, args| {
                let Some(args) = args else { return Ok(()) };
                let mut kind = COREWEBVIEW2_KEY_EVENT_KIND::default();
                args.KeyEventKind(&mut kind)?;
                let mut key = 0;
                args.VirtualKey(&mut key)?;
                let down = kind == COREWEBVIEW2_KEY_EVENT_KIND_KEY_DOWN;
                let name = key_name(key).filter(|_| down);
                if name.is_some_and(|name| shell::key(&app, &name)) {
                    args.SetHandled(true)?;
                }
                Ok(())
            })),
            &mut token,
        )
    }
}

/// A key as the menus write it ("Ctrl+R"), with what is held now.
fn key_name(key: u32) -> Option<String> {
    // SAFETY: a question about this thread's keys.
    let held = |k: VIRTUAL_KEY| unsafe { GetKeyState(k.0.into()) } < 0;
    let key = match key {
        0x30..=0x39 | 0x41..=0x5A => char::from_u32(key)?.to_string(),
        k if k == u32::from(VK_OEM_PLUS.0) || k == u32::from(VK_ADD.0) => "=".into(),
        k if k == u32::from(VK_OEM_MINUS.0) || k == u32::from(VK_SUBTRACT.0) => "-".into(),
        k if k == u32::from(VK_F11.0) => "F11".into(),
        _ => return None,
    };
    // AltGr is Ctrl and Alt together, and writes a character. Shift is held for "+".
    if held(VK_MENU) || (held(VK_SHIFT) && key != "=") {
        return None;
    }
    Some(if held(VK_CONTROL) {
        format!("Ctrl+{key}")
    } else {
        key
    })
}

fn yes(get: impl FnOnce(*mut BOOL) -> Result<()>) -> bool {
    let mut v = BOOL::default();
    get(&mut v).is_ok() && v.as_bool()
}

fn address(get: impl FnOnce(*mut PWSTR) -> Result<()>) -> Option<Url> {
    let mut v = PWSTR::null();
    get(&mut v).ok()?;
    Url::parse(&take_pwstr(v)).ok()
}

/// The processes that draw pages for this program: its own web engine's alone, and it has one view.
fn drawing(w: &tauri::webview::PlatformWebview) -> Result<Vec<u32>> {
    let mut all = Vec::new();
    // SAFETY: Tauri gives the live environment, on the thread that made it.
    unsafe {
        let infos = w
            .environment()
            .cast::<ICoreWebView2Environment8>()?
            .GetProcessInfos()?;
        let mut count = 0;
        infos.Count(&mut count)?;
        for i in 0..count {
            let info = infos.GetValueAtIndex(i)?;
            let mut kind = COREWEBVIEW2_PROCESS_KIND::default();
            info.Kind(&mut kind)?;
            if kind == COREWEBVIEW2_PROCESS_KIND_RENDERER {
                let mut pid = 0;
                info.ProcessId(&mut pid)?;
                all.push(pid as u32);
            }
        }
    }
    Ok(all)
}

/// Lets the processes that draw pages step back behind an engine on this computer, whose sound runs
/// above all ordinary programs and whose other threads are ordinary ones.
pub fn gentle(window: &WebviewWindow) -> tauri::Result<()> {
    window.with_webview(|w| {
        for pid in drawing(&w).unwrap_or_default() {
            // SAFETY: a process of our own web engine's; its handle is closed again.
            unsafe {
                if let Ok(process) = OpenProcess(PROCESS_SET_INFORMATION, false, pid) {
                    let _ = SetPriorityClass(process, BELOW_NORMAL_PRIORITY_CLASS);
                    let _ = CloseHandle(process);
                }
            }
        }
    })
}

/// The computer's memory in bytes; 0: not known.
pub fn memory() -> u64 {
    let mut all = MEMORYSTATUSEX {
        dwLength: size_of::<MEMORYSTATUSEX>() as u32,
        ..Default::default()
    };
    // SAFETY: the structure says its size.
    let asked = unsafe { GlobalMemoryStatusEx(&mut all) };
    asked.map_or(0, |()| all.ullTotalPhys)
}

/// Tells of a page whose process has taken more than [`heavy`].
pub fn weigh(window: &WebviewWindow) -> tauri::Result<()> {
    let app = window.app_handle().clone();
    window.with_webview(move |w| {
        let takes = |pid| {
            let mut memory = PROCESS_MEMORY_COUNTERS::default();
            let size = size_of::<PROCESS_MEMORY_COUNTERS>() as u32;
            // SAFETY: a process of our own web engine's; its handle is closed again.
            unsafe {
                let process = OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, false, pid).ok()?;
                let asked = GetProcessMemoryInfo(process, &mut memory, size);
                let _ = CloseHandle(process);
                asked.ok()?;
            }
            Some(memory.PagefileUsage as u64)
        };
        let all = drawing(&w).unwrap_or_default();
        if all.into_iter().filter_map(takes).any(|m| m > heavy()) {
            shell::told(&app, Told::Floods);
        }
    })
}

/// Ends the process that draws the page now. Navigating away may leave one that hangs behind, at
/// full load beside whatever plays sound.
pub fn end_page(window: &WebviewWindow) -> tauri::Result<()> {
    window.with_webview(|w| {
        for pid in drawing(&w).unwrap_or_default() {
            // SAFETY: a process of our own web engine's; its handle is closed again.
            unsafe {
                if let Ok(process) = OpenProcess(PROCESS_TERMINATE, false, pid) {
                    if let Ok(mut by_us) = BY_US.lock() {
                        *by_us = Some(std::time::Instant::now());
                    }
                    let _ = TerminateProcess(process, 0);
                    let _ = CloseHandle(process);
                }
            }
        }
    })
}

/// Stops the page on its way; the one in the window stays.
pub fn stop(window: &WebviewWindow) -> tauri::Result<()> {
    window.with_webview(|w| {
        // SAFETY: Tauri gives the live controller, on the thread that made it.
        let _ = unsafe { w.controller().CoreWebView2().and_then(|v| v.Stop()) };
    })
}

/// The buttons are the system's Yes and No.
pub fn ask(window: &WebviewWindow, q: Question, answer: impl FnOnce(bool) + Send + 'static) {
    let mut answer = Answer(Some(Box::new(answer)));
    let Ok(parent) = window.hwnd().map(|h| h.0 as isize) else {
        return;
    };
    // Its own thread: it returns with the answer, and the window goes on drawing meanwhile.
    std::thread::spawn(move || {
        let text = HSTRING::from(format!("{}\n\n{}", q.ask, q.about));
        // SAFETY: a window's handle may be stale: the call then fails, which is a no.
        let said = unsafe {
            MessageBoxW(
                Some(HWND(parent as _)),
                &text,
                w!("Anyway"),
                MB_YESNO | MB_ICONQUESTION | MB_DEFBUTTON2,
            )
        };
        answer.give(said == IDYES);
    });
}

/// Before the system is asked to open an address, on a thread of its own: some programs it hands
/// that to are reached over COM.
pub fn before_opening() {
    // SAFETY: once on a thread that ends after its one task; a failure is found by that task.
    let _ = unsafe { CoInitializeEx(None, COINIT_APARTMENTTHREADED | COINIT_DISABLE_OLE1DDE) };
}
