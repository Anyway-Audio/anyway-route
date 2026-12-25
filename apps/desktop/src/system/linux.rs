// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 Chase Fiore

//! WebKitGTK.

use std::cell::RefCell;
use std::ffi::CString;
use std::rc::Rc;

use gtk::prelude::*;
use tauri::{AppHandle, Manager, Url, WebviewWindow};
use webkit2gtk::glib::translate::{IntoGlib, ToGlibPtr, from_glib_full};
use webkit2gtk::glib::{self, gobject_ffi};
use webkit2gtk::{
    LoadEvent, NavigationPolicyDecision, NavigationPolicyDecisionExt, NavigationType, NetworkError,
    PolicyDecisionExt, PolicyDecisionType, ScriptDialogType, URIRequestExt, UserContentManager,
    UserContentManagerExt, WebView, WebViewExt, ffi, gio,
};

use super::{Answer, ENDLESS, Question, RULES, Told};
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
        // wry destroys the web view when its page calls window.close().
        forget_handlers(&view, c"close");
        // wry asks of an address alone, without what brought it about: the same question is put
        // here, and what goes to the browser is a link the person pressed. Never a frame: what it
        // loads is no pressed link.
        forget_handlers(&view, c"decide-policy");
        let to = app.clone();
        view.connect_decide_policy(move |view, decision, kind| {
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
                view.terminate_web_process();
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
        // No dialog is an engine's page's: it could say what it likes, again and again, in one of
        // the system's. A question before it goes is answered yes.
        view.connect_script_dialog(|_, dialog| {
            if dialog.dialog_type() == ScriptDialogType::BeforeUnloadConfirm {
                dialog.confirm_set_confirmed(true);
            }
            true
        });
        view.connect_print(|_, _| true);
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
        view.connect_web_process_terminated(move |_, _| shell::told(&to, Told::Ended));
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
            } else {
                ffi::webkit_user_content_manager_add_filter(pages.to_glib_none().0, filter);
                ffi::webkit_user_content_filter_unref(filter);
            }
            shell::told(&app, Told::Ruled);
        }
    }
    let folder = app.path().app_cache_dir().unwrap_or_default().join("rules");
    let Ok(folder) = CString::new(folder.as_os_str().as_encoded_bytes()) else {
        return shell::told(app, Told::Ruled);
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

/// Stops the page on its way; the one in the window stays.
pub fn stop(window: &WebviewWindow) -> tauri::Result<()> {
    window.with_webview(|w| w.inner().stop_loading())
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
