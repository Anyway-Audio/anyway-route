// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 Chase Fiore

//! WebKitGTK.

use std::cell::RefCell;
use std::ffi::CString;
use std::io::Read;
use std::os::fd::IntoRawFd;
use std::rc::Rc;
use std::sync::atomic::{AtomicI32, Ordering};
use std::sync::{Mutex, PoisonError};

use gtk::prelude::*;
use tauri::{AppHandle, Manager, Url, WebviewWindow};
use webkit2gtk::glib::translate::{IntoGlib, ToGlibPtr, from_glib_full};
use webkit2gtk::glib::{self, gobject_ffi};
use webkit2gtk::{
    AuthenticationRequestExt, ColorChooserRequestExt, FileChooserRequestExt, LoadEvent,
    NavigationPolicyDecision, NavigationPolicyDecisionExt, NavigationType, NetworkError,
    PolicyDecisionExt, PolicyDecisionType, ScriptDialogType, SettingsExt, URIRequestExt,
    UserContentManager, UserContentManagerExt, WebProcessTerminationReason, WebView, WebViewExt,
    ffi, gio,
};

use super::{Answer, ENDLESS, Question, RULES, Told, heavy};
use crate::shell;

/// Sets up the web view of a window just made, before any engine's page is in it.
pub fn set_up(window: &WebviewWindow) -> tauri::Result<()> {
    let app = window.app_handle().clone();
    window.with_webview(move |w| {
        let view = w.inner();
        if let Some(pages) = view.user_content_manager() {
            pages.unregister_script_message_handler("ipc");
            rule(&app, pages);
        }
        if let Some(settings) = WebViewExt::settings(&view) {
            // It keeps the process of a page that was left, for the way back there is none of.
            settings.set_enable_page_cache(false);
            // The title says whose page it is: none covers it.
            settings.set_enable_fullscreen(false);
        }
        // wry destroys the web view when its page calls window.close().
        forget_handlers(&view, c"close");
        // wry asks of an address alone, without what brought it about: the same question is put
        // here, and what goes to the browser is a link the person pressed. Never a frame: what it
        // loads is no pressed link.
        forget_handlers(&view, c"decide-policy");
        let to = app.clone();
        view.connect_decide_policy(move |_, decision, kind| {
            let new_window = match kind {
                PolicyDecisionType::NavigationAction => false,
                PolicyDecisionType::NewWindowAction => true,
                _ => return false,
            };
            let action = decision
                .dynamic_cast_ref::<NavigationPolicyDecision>()
                .and_then(|d| d.navigation_action());
            let uri = action.as_ref().and_then(|a| a.request()?.uri());
            // Each address is read here, in the program's memory. No page has one of this length but
            // to fill it: the page is ended.
            if uri.as_ref().is_some_and(|u| u.len() > ENDLESS) {
                decision.ignore();
                shell::told(&to, Told::Floods);
                return true;
            }
            let url = uri.and_then(|u| Url::parse(&u).ok());
            let (Some(action), Some(url)) = (action, url) else {
                decision.ignore();
                return true;
            };
            if !new_window && shell::went(&to, &url) {
                decision.use_();
                return true;
            }
            if action.is_user_gesture() && action.navigation_type() == NavigationType::LinkClicked {
                shell::go_out(&to, &url, true);
            }
            decision.ignore();
            true
        });
        // history.replaceState and pushState too give this program an address each.
        let to = app.clone();
        view.connect_uri_notify(move |view| {
            if view.uri().is_some_and(|u| u.len() > ENDLESS) {
                // Here and now: a hundred more may wait to be read.
                view.terminate_web_process();
                shell::told(&to, Told::Floods);
            }
        });
        // No dialog is an engine's page's: it could say what it likes, again and again, in one of
        // the system's. A question before it goes is answered yes.
        view.connect_script_dialog(|_, dialog| {
            if dialog.dialog_type() == ScriptDialogType::BeforeUnloadConfirm {
                dialog.confirm_set_confirmed(true);
            }
            true
        });
        view.connect_print(|_, _| true);
        // Nor the web engine's box for a password, in which the engine's server puts words of its
        // own; nor one for a file or a colour.
        view.connect_authenticate(|_, request| {
            request.cancel();
            true
        });
        view.connect_run_file_chooser(|_, request| {
            request.cancel();
            true
        });
        view.connect_run_color_chooser(|_, request| {
            request.cancel();
            true
        });
        let to = app.clone();
        view.connect_load_failed(move |_, event, uri, error| {
            // Not one that was stopped, or gave way to another.
            if event == LoadEvent::Started
                && !error.matches(NetworkError::Cancelled)
                && let Ok(url) = Url::parse(uri)
            {
                shell::told(&to, Told::Failed(url));
            }
            // No page of the web engine's own about it.
            true
        });
        let to = app.clone();
        view.connect_web_process_terminated(move |_, why| {
            if why != WebProcessTerminationReason::TerminatedByApi {
                shell::told(&to, Told::Ended);
            }
        });
    })
}

/// Takes the handlers wry has set for `signal` away.
fn forget_handlers(view: &WebView, signal: &std::ffi::CStr) {
    // SAFETY: the instance is a live web view, the signal one of its type's; only handlers are
    // looked for by the signal, so that the null pointers are not read.
    unsafe {
        let id = gobject_ffi::g_signal_lookup(signal.as_ptr(), WebView::static_type().into_glib());
        gobject_ffi::g_signal_handlers_disconnect_matched(
            view.as_ptr().cast(),
            gobject_ffi::G_SIGNAL_MATCH_ID,
            id,
            0,
            std::ptr::null_mut(),
            std::ptr::null_mut(),
            std::ptr::null_mut(),
        );
    }
}

/// Has [`RULES`] kept, and says when they are. (The filter store has no binding in Rust.)
fn rule(app: &AppHandle, pages: UserContentManager) {
    struct Waits(AppHandle, UserContentManager);
    unsafe extern "C" fn saved(
        store: *mut gobject_ffi::GObject,
        result: *mut gio::ffi::GAsyncResult,
        waits: glib::ffi::gpointer,
    ) {
        // SAFETY: `waits` is the box given to the one call this answers, on the same thread.
        unsafe {
            let Waits(app, pages) = *Box::from_raw(waits.cast::<Waits>());
            let mut error = std::ptr::null_mut();
            let filter =
                ffi::webkit_user_content_filter_store_save_finish(store.cast(), result, &mut error);
            if filter.is_null() {
                let error: glib::Error = from_glib_full(error);
                crate::note!("the web engine takes no rules: {error}");
                return shell::told(&app, Told::Unruled);
            }
            ffi::webkit_user_content_manager_add_filter(pages.to_glib_none().0, filter);
            ffi::webkit_user_content_filter_unref(filter);
            shell::told(&app, Told::Ruled);
        }
    }
    let folder = app.path().app_cache_dir().unwrap_or_default().join("rules");
    let Ok(folder) = CString::new(folder.as_os_str().as_encoded_bytes()) else {
        return shell::told(app, Told::Unruled);
    };
    let rules = glib::Bytes::from_static(RULES.as_bytes());
    let waits = Box::new(Waits(app.clone(), pages));
    // SAFETY: the strings and the bytes live through the call, which copies what it keeps; the
    // store is held by the call until its answer.
    unsafe {
        let store = ffi::webkit_user_content_filter_store_new(folder.as_ptr());
        ffi::webkit_user_content_filter_store_save(
            store,
            c"anyway".as_ptr(),
            rules.to_glib_none().0,
            std::ptr::null_mut(),
            Some(saved),
            Box::into_raw(waits).cast(),
        );
        gobject_ffi::g_object_unref(store.cast());
    }
}

/// Ends the process that draws the page now. Navigating away leaves one that hangs behind, at full
/// load beside whatever plays sound.
pub fn end_page(window: &WebviewWindow) -> tauri::Result<()> {
    window.with_webview(|w| w.inner().terminate_web_process())
}

/// How much the processes that draw pages step back behind others, as `nice` counts.
const GENTLE: libc::c_int = 5;

/// Lets the processes that draw pages step back behind an engine on this computer, whose threads
/// that do not run in real time are ordinary ones. (Linux counts this within one group of
/// processes; a service and a desktop's program are in two, which share a processor evenly.)
pub fn gentle(_window: &WebviewWindow) -> tauri::Result<()> {
    std::thread::spawn(|| {
        for pid in web_processes() {
            // Of each thread; those to come have it of the one that starts them.
            let threads = std::fs::read_dir(format!("/proc/{pid}/task"));
            for thread in threads.into_iter().flatten().flatten() {
                if let Some(id) = thread.file_name().to_str().and_then(|n| n.parse().ok()) {
                    // SAFETY: a number for a thread of our own.
                    unsafe { libc::setpriority(libc::PRIO_PROCESS, id, GENTLE) };
                }
            }
        }
    });
    Ok(())
}

/// The computer's memory in bytes; 0: not known.
pub fn memory() -> u64 {
    // SAFETY: questions without arguments of ours.
    let (pages, size) = unsafe {
        (
            libc::sysconf(libc::_SC_PHYS_PAGES),
            libc::sysconf(libc::_SC_PAGESIZE),
        )
    };
    u64::try_from(pages).unwrap_or(0) * u64::try_from(size).unwrap_or(0)
}

/// Tells of a page whose process has taken more than [`heavy`]. Which processes there are is looked
/// up when `anew` only: it goes through all of the computer's.
pub fn weigh(window: &WebviewWindow, anew: bool) -> tauri::Result<()> {
    static KNOWN: Mutex<Vec<libc::pid_t>> = Mutex::new(Vec::new());
    let app = window.app_handle().clone();
    std::thread::spawn(move || {
        let mut known = KNOWN.lock().unwrap_or_else(PoisonError::into_inner);
        if anew {
            *known = web_processes();
        }
        // SAFETY: a question without arguments of ours.
        let page = unsafe { libc::sysconf(libc::_SC_PAGESIZE) } as u64;
        let takes = |pid: &libc::pid_t| {
            let sizes = std::fs::read_to_string(format!("/proc/{pid}/statm")).ok()?;
            Some(sizes.split(' ').nth(1)?.parse::<u64>().ok()? * page)
        };
        if known.iter().filter_map(takes).any(|m| m > heavy()) {
            shell::told(&app, Told::Floods);
        }
    });
    Ok(())
}

/// Ends every process of the web engine's that draws for this program, as the program ends: one
/// that hangs would not notice.
pub fn end_all() {
    for pid in web_processes() {
        // SAFETY: a signal to a process of our own.
        unsafe { libc::kill(pid, libc::SIGKILL) };
    }
}

/// The web engine's processes that draw pages, below this one.
fn web_processes() -> Vec<libc::pid_t> {
    let all = std::fs::read_dir("/proc").into_iter().flatten().flatten();
    // Its ID, its parent's, its name.
    let all: Vec<(u32, u32, String)> = all
        .filter_map(|entry| {
            let pid = entry.file_name().to_str()?.parse().ok()?;
            let stat = std::fs::read_to_string(entry.path().join("stat")).ok()?;
            let (name, rest) = stat.split_once('(')?.1.rsplit_once(')')?;
            let parent = rest.split_whitespace().nth(1)?.parse().ok()?;
            Some((pid, parent, name.to_string()))
        })
        .collect();
    let ours = |mut pid: u32| {
        // A sandbox may stand between.
        for _ in 0..8 {
            match all.iter().find(|(p, ..)| *p == pid) {
                Some((_, parent, _)) if *parent == std::process::id() => return true,
                Some((_, parent, _)) => pid = *parent,
                None => return false,
            }
        }
        false
    };
    let draws = |name: &str| name.starts_with("WebKitWebProces");
    all.iter()
        .filter(|(pid, _, name)| draws(name) && ours(*pid))
        .map(|(pid, ..)| *pid as libc::pid_t)
        .collect()
}

/// Asked to end by the system or a shell, the app ends as by Quit, with all that is its own. A signal
/// it was started to ignore (`nohup`, a shell's `&`) stays ignored.
pub fn hear_signals(app: &AppHandle) {
    /// The pipe a signal is passed on by: all a handler may do is write.
    static TO: AtomicI32 = AtomicI32::new(-1);
    extern "C" fn heard(_: libc::c_int) {
        // SAFETY: write is allowed in a signal's handler; the byte lives through the call.
        unsafe { libc::write(TO.load(Ordering::SeqCst), [1u8].as_ptr().cast(), 1) };
    }
    let Ok((mut from, to)) = std::io::pipe() else {
        return;
    };
    TO.store(to.into_raw_fd(), Ordering::SeqCst);
    for signal in [libc::SIGTERM, libc::SIGINT, libc::SIGHUP] {
        // SAFETY: all zeros is a sigaction; the call only fills it.
        let ignored = unsafe {
            let mut now: libc::sigaction = std::mem::zeroed();
            libc::sigaction(signal, std::ptr::null(), &mut now) == 0
                && now.sa_sigaction == libc::SIG_IGN
        };
        if ignored {
            continue;
        }
        // SAFETY: the handler does nothing but write.
        unsafe { libc::signal(signal, heard as *const () as libc::sighandler_t) };
    }
    let app = app.clone();
    std::thread::spawn(move || {
        while from.read_exact(&mut [0]).is_ok() {
            app.exit(0);
        }
    });
}

/// Stops the page on its way; the one in the window stays.
pub fn stop(window: &WebviewWindow) -> tauri::Result<()> {
    window.with_webview(|w| w.inner().stop_loading())
}

/// Asks where to save a file offered as `name`, and gives `answer` the place; None: not at all.
/// Returns at once. To be called on the main thread.
pub fn save_as(
    window: &WebviewWindow,
    folder: Option<&std::path::Path>,
    name: &str,
    answer: impl FnOnce(Option<std::path::PathBuf>) + Send + 'static,
) {
    let Ok(parent) = window.gtk_window() else {
        return answer(None);
    };
    let dialog = gtk::FileChooserNative::new(
        None,
        Some(&parent),
        gtk::FileChooserAction::Save,
        None,
        None,
    );
    dialog.set_do_overwrite_confirmation(true);
    if let Some(folder) = folder {
        dialog.set_current_folder(folder);
    }
    dialog.set_current_name(name);
    let answer = RefCell::new(Some(answer));
    // GTK does not hold a native dialog: the signal's handler does, until it is answered.
    let held = RefCell::new(Some(dialog.clone()));
    dialog.connect_response(move |dialog, response| {
        let to = (response == gtk::ResponseType::Accept)
            .then(|| dialog.filename())
            .flatten();
        if let Some(answer) = answer.borrow_mut().take() {
            answer(to);
        }
        held.borrow_mut().take();
    });
    dialog.show();
}

pub fn ask(window: &WebviewWindow, q: Question, answer: impl FnOnce(bool) + Send + 'static) {
    let answer = Answer(Some(Box::new(answer)));
    let Ok(parent) = window.gtk_window() else {
        return;
    };
    let dialog = gtk::MessageDialog::new(
        Some(&parent),
        gtk::DialogFlags::MODAL | gtk::DialogFlags::DESTROY_WITH_PARENT,
        gtk::MessageType::Question,
        gtk::ButtonsType::None,
        &q.ask,
    );
    dialog.set_secondary_text(Some(&q.about));
    dialog.add_button(q.no, gtk::ResponseType::No);
    dialog.add_button(q.yes, gtk::ResponseType::Yes);
    dialog.set_default_response(gtk::ResponseType::No);
    // Held by both: a dialog that goes with its window is a no.
    let answer = Rc::new(RefCell::new(answer));
    let last = answer.clone();
    dialog.connect_response(move |dialog, response| {
        answer.borrow_mut().give(response == gtk::ResponseType::Yes);
        // SAFETY: nothing uses the dialog after this.
        unsafe { dialog.destroy() };
    });
    dialog.connect_destroy(move |_| last.borrow_mut().give(false));
    dialog.show_all();
}
