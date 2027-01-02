// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 Chase Fiore

//! WKWebView. It shows no dialog and prints nothing for a page, and `window.close()` does nothing,
//! where the program does not provide for it, as here.

use std::cell::{Cell, RefCell};
use std::ptr::NonNull;
use std::time::{Duration, Instant};

use block2::{Block, RcBlock};
use objc2::rc::{Retained, autoreleasepool};
use objc2::runtime::{AnyObject, NSObject, NSObjectProtocol, ProtocolObject};
use objc2::{DefinedClass, MainThreadMarker, MainThreadOnly, define_class, msg_send};
use objc2_app_kit::{
    NSAlert, NSAlertSecondButtonReturn, NSEvent, NSEventMask, NSModalResponse, NSWindow,
};
use objc2_foundation::{
    NSDictionary, NSError, NSKeyValueChangeKey, NSKeyValueObservingOptions,
    NSObjectNSKeyValueObserverRegistration, NSString, NSURLErrorCancelled, NSURLErrorDomain,
    ns_string,
};
use objc2_web_kit::{
    WKContentRuleList, WKContentRuleListStore, WKDownload, WKFrameInfo, WKMediaCaptureType,
    WKNavigation, WKNavigationAction, WKNavigationActionPolicy, WKNavigationDelegate,
    WKNavigationResponse, WKNavigationResponsePolicy, WKNavigationType, WKPermissionDecision,
    WKSecurityOrigin, WKUIDelegate, WKUserContentController, WKWebView, WKWebViewConfiguration,
    WKWindowFeatures,
};
use tauri::{AppHandle, Manager, Url, WebviewWindow};

use super::{Answer, BY_US, ENDLESS, Question, RULES, Told, an_end, heavy};
use crate::{note, shell};

/// How long after a press what a page does may come of it.
const PRESS: Duration = Duration::from_secs(1);

thread_local! {
    /// When the person last pressed a button or a key in this app.
    static PRESSED: Cell<Option<Instant>> = const { Cell::new(None) };
    static WATCHED: Cell<bool> = const { Cell::new(false) };
    /// The web view's delegates, which the web view itself does not hold.
    static REFUSES: RefCell<Option<Retained<Refuses>>> = const { RefCell::new(None) };
    static EAR: RefCell<Option<Retained<Ear>>> = const { RefCell::new(None) };
}

/// Whether the person has just pressed something in this app.
pub fn pressed() -> bool {
    PRESSED.get().is_some_and(|t| t.elapsed() < PRESS)
}

struct Hears {
    app: AppHandle,
    /// wry's own, which goes on doing its work.
    wry: Retained<ProtocolObject<dyn WKNavigationDelegate>>,
    of: Retained<WKWebView>,
}

impl Drop for Ear {
    fn drop(&mut self) {
        // SAFETY: observed since `set_up`.
        unsafe {
            self.ivars()
                .of
                .removeObserver_forKeyPath(self, ns_string!("URL"))
        };
    }
}

define_class!(
    #[unsafe(super(NSObject))]
    #[thread_kind = MainThreadOnly]
    #[ivars = Hears]
    struct Ear;

    unsafe impl NSObjectProtocol for Ear {}

    impl Ear {
        /// The address has changed: history.replaceState and pushState too give this program one each.
        #[unsafe(method(observeValueForKeyPath:ofObject:change:context:))]
        fn moved(
            &self,
            _path: Option<&NSString>,
            _of: Option<&AnyObject>,
            _change: Option<&NSDictionary<NSKeyValueChangeKey, AnyObject>>,
            _context: *mut std::ffi::c_void,
        ) {
            // SAFETY: a getter, on the main thread, where WebKit tells of it.
            let long = autoreleasepool(|_| {
                let url = unsafe { self.ivars().of.URL() }.and_then(|u| u.absoluteString());
                url.is_some_and(|u| u.length() > ENDLESS)
            });
            if long {
                // Here and now: a hundred more may wait to be read.
                end(&self.ivars().of);
                shell::told(&self.ivars().app, Told::Floods);
            }
        }
    }

    unsafe impl WKNavigationDelegate for Ear {
        #[unsafe(method(webView:decidePolicyForNavigationAction:decisionHandler:))]
        fn action(
            &self,
            view: &WKWebView,
            action: &WKNavigationAction,
            handler: &Block<dyn Fn(WKNavigationActionPolicy)>,
        ) {
            // SAFETY: getters of a live action, on the main thread.
            let (link, frame, url) = unsafe {
                (
                    action.navigationType() == WKNavigationType::LinkActivated,
                    action.targetFrame().is_some_and(|f| !f.isMainFrame()),
                    action.request().URL().and_then(|u| u.absoluteString()),
                )
            };
            let url = url.map(|u| u.to_string());
            if url.as_ref().is_some_and(|u| u.len() > ENDLESS) {
                handler.call((WKNavigationActionPolicy::Cancel,));
                return shell::told(&self.ivars().app, Told::Floods);
            }
            // A link goes to the browser; never what a frame loads, or a script by itself.
            if let Some(url) = url.and_then(|u| Url::parse(&u).ok())
                && link
                && !frame
            {
                shell::go_out(&self.ivars().app, &url, pressed());
            }
            // SAFETY: the same method with the same arguments, to the delegate that had it.
            // It asks shell::went, for frames too.
            unsafe {
                msg_send![&*self.ivars().wry, webView: view, decidePolicyForNavigationAction: action, decisionHandler: handler]
            }
        }

        #[unsafe(method(webView:decidePolicyForNavigationResponse:decisionHandler:))]
        fn response(
            &self,
            view: &WKWebView,
            response: &WKNavigationResponse,
            handler: &Block<dyn Fn(WKNavigationResponsePolicy)>,
        ) {
            // SAFETY: as above.
            unsafe {
                msg_send![&*self.ivars().wry, webView: view, decidePolicyForNavigationResponse: response, decisionHandler: handler]
            }
        }

        // Without these two WebKit drops a download; wry's delegate gives it to shell's handler.
        #[unsafe(method(webView:navigationAction:didBecomeDownload:))]
        fn action_download(
            &self,
            view: &WKWebView,
            action: &WKNavigationAction,
            download: &WKDownload,
        ) {
            // SAFETY: as above.
            unsafe {
                msg_send![&*self.ivars().wry, webView: view, navigationAction: action, didBecomeDownload: download]
            }
        }

        #[unsafe(method(webView:navigationResponse:didBecomeDownload:))]
        fn response_download(
            &self,
            view: &WKWebView,
            response: &WKNavigationResponse,
            download: &WKDownload,
        ) {
            // SAFETY: as above.
            unsafe {
                msg_send![&*self.ivars().wry, webView: view, navigationResponse: response, didBecomeDownload: download]
            }
        }

        #[unsafe(method(webView:didCommitNavigation:))]
        fn commit(&self, view: &WKWebView, navigation: Option<&WKNavigation>) {
            // SAFETY: as above.
            unsafe { msg_send![&*self.ivars().wry, webView: view, didCommitNavigation: navigation] }
        }

        #[unsafe(method(webView:didFinishNavigation:))]
        fn finish(&self, view: &WKWebView, navigation: Option<&WKNavigation>) {
            // SAFETY: as above.
            unsafe { msg_send![&*self.ivars().wry, webView: view, didFinishNavigation: navigation] }
        }

        #[unsafe(method(webView:didFailProvisionalNavigation:withError:))]
        fn failed(&self, _view: &WKWebView, _navigation: Option<&WKNavigation>, error: &NSError) {
            // SAFETY: a constant of Foundation's.
            let web = &*error.domain() == unsafe { NSURLErrorDomain };
            // Not one that was stopped, or gave way to another (WebKit's own domain).
            if !web || error.code() == NSURLErrorCancelled {
                return;
            }
            let url = error
                .userInfo()
                .objectForKey(ns_string!("NSErrorFailingURLStringKey"))
                .and_then(|u| u.downcast::<NSString>().ok())
                .and_then(|u| Url::parse(&u.to_string()).ok());
            if let Some(url) = url {
                shell::told(&self.ivars().app, Told::Failed(url));
            }
        }

        #[unsafe(method(webViewWebContentProcessDidTerminate:))]
        fn ended(&self, _view: &WKWebView) {
            shell::told(&self.ivars().app, an_end());
        }
    }
);

define_class!(
    /// What WebKit asks of a program for its page. All that is not here (a file, a dialog, a
    /// password) it takes for refused: wry's own delegate, in whose place this is, opens files.
    #[unsafe(super(NSObject))]
    #[thread_kind = MainThreadOnly]
    struct Refuses;

    unsafe impl NSObjectProtocol for Refuses {}

    unsafe impl WKUIDelegate for Refuses {
        /// A link to a new window has been heard of in `Ear` by then.
        #[unsafe(method_id(webView:createWebViewWithConfiguration:forNavigationAction:windowFeatures:))]
        fn window(
            &self,
            _view: &WKWebView,
            _configuration: &WKWebViewConfiguration,
            _action: &WKNavigationAction,
            _features: &WKWindowFeatures,
        ) -> Option<Retained<WKWebView>> {
            None
        }

        #[unsafe(method(webView:requestMediaCapturePermissionForOrigin:initiatedByFrame:type:decisionHandler:))]
        fn capture(
            &self,
            _view: &WKWebView,
            _origin: &WKSecurityOrigin,
            _frame: &WKFrameInfo,
            _kind: WKMediaCaptureType,
            decide: &Block<dyn Fn(WKPermissionDecision)>,
        ) {
            decide.call((WKPermissionDecision::Deny,));
        }
    }
);

/// Sets up the web view of a window just made, before any engine's page is in it.
pub fn set_up(window: &WebviewWindow) -> tauri::Result<()> {
    let app = window.app_handle().clone();
    window.with_webview(move |w| {
        let Some(mtm) = MainThreadMarker::new() else {
            return;
        };
        // SAFETY: Tauri gives the live web view and its controller, on the main thread.
        let (view, pages) = unsafe {
            (
                &*w.inner().cast::<WKWebView>(),
                Retained::retain(w.controller().cast::<WKUserContentController>()),
            )
        };
        if let Some(pages) = pages {
            // SAFETY: the name wry has registered.
            unsafe { pages.removeScriptMessageHandlerForName(ns_string!("ipc")) };
            rule(&app, pages, mtm);
        }
        // SAFETY: a getter, on the main thread.
        if let Some(wry) = unsafe { view.navigationDelegate() } {
            // SAFETY: as above.
            let Some(of) = (unsafe { Retained::retain(w.inner().cast::<WKWebView>()) }) else {
                return;
            };
            let ear = mtm.alloc::<Ear>().set_ivars(Hears { app, wry, of });
            // SAFETY: NSObject's init.
            let ear: Retained<Ear> = unsafe { msg_send![super(ear), init] };
            // SAFETY: the web view does not hold its delegate; EAR does, until the next window's
            // takes its place.
            unsafe { view.setNavigationDelegate(Some(ProtocolObject::from_ref(&*ear))) };
            // SAFETY: Ear has the method for it, and stops observing before it goes.
            unsafe {
                view.addObserver_forKeyPath_options_context(
                    &ear,
                    ns_string!("URL"),
                    NSKeyValueObservingOptions::empty(),
                    std::ptr::null_mut(),
                );
            }
            EAR.set(Some(ear));
        }
        let refuses = mtm.alloc::<Refuses>().set_ivars(());
        // SAFETY: NSObject's init; and the web view does not hold its delegate, REFUSES does.
        unsafe {
            let refuses: Retained<Refuses> = msg_send![super(refuses), init];
            view.setUIDelegate(Some(ProtocolObject::from_ref(&*refuses)));
            REFUSES.set(Some(refuses));
            // The title says whose page it is: none covers it.
            let preferences = view.configuration().preferences();
            preferences.setElementFullscreenEnabled(false);
        }
        watch_presses();
    })
}

fn watch_presses() {
    if WATCHED.replace(true) {
        return;
    }
    let seen = RcBlock::new(|event: NonNull<NSEvent>| {
        PRESSED.set(Some(Instant::now()));
        event.as_ptr()
    });
    let presses = NSEventMask::LeftMouseDown | NSEventMask::LeftMouseUp | NSEventMask::KeyDown;
    // SAFETY: the block gives back the event it was given.
    let monitor = unsafe { NSEvent::addLocalMonitorForEventsMatchingMask_handler(presses, &seen) };
    // For as long as the app runs.
    std::mem::forget(monitor);
}

/// Has [`RULES`] kept, and says when they are.
fn rule(app: &AppHandle, pages: Retained<WKUserContentController>, mtm: MainThreadMarker) {
    let to = app.clone();
    let done = RcBlock::new(move |rules: *mut WKContentRuleList, error: *mut NSError| {
        // SAFETY: WebKit gives one or the other, null or alive through the call.
        match unsafe { (rules.as_ref(), error.as_ref()) } {
            // SAFETY: on the main thread, where WebKit answers.
            (Some(rules), _) => {
                unsafe { pages.addContentRuleList(rules) };
                shell::told(&to, Told::Ruled);
            }
            (None, e) => {
                let why = e.map(|e| e.localizedDescription().to_string());
                note!("the web engine takes no rules: {}", why.unwrap_or_default());
                shell::told(&to, Told::Unruled);
            }
        }
    });
    // SAFETY: neither the name nor the rules are nil.
    unsafe {
        let Some(store) = WKContentRuleListStore::defaultStore(mtm) else {
            return shell::told(app, Told::Unruled);
        };
        store.compileContentRuleListForIdentifier_encodedContentRuleList_completionHandler(
            Some(ns_string!("anyway")),
            Some(&NSString::from_str(RULES)),
            Some(&done),
        );
    }
}

/// The process that draws the page now, by a method of WebKit's own that is not in its
/// documentation; None where it is not there (any more), or there is none.
fn process(view: &WKWebView) -> Option<libc::pid_t> {
    let method = objc2::sel!(_webProcessIdentifier);
    if !view.respondsToSelector(method) {
        return None;
    }
    // SAFETY: WebKit's source has it as `@property (readonly) pid_t`.
    let pid: libc::pid_t = unsafe { msg_send![view, _webProcessIdentifier] };
    (pid > 1).then_some(pid)
}

/// Lets the process that draws the page step back behind an engine on this computer, whose sound
/// runs in real time and whose other threads are ordinary ones.
pub fn gentle(window: &WebviewWindow) -> tauri::Result<()> {
    window.with_webview(|w| {
        // SAFETY: Tauri gives the live web view, on the main thread.
        let view = unsafe { &*w.inner().cast::<WKWebView>() };
        if let Some(pid) = process(view) {
            // SAFETY: a number for the web engine's process of our own view.
            unsafe { libc::setpriority(libc::PRIO_PROCESS, pid as libc::id_t, 5) };
        }
    })
}

/// The computer's memory in bytes; 0: not known.
pub fn memory() -> u64 {
    let mut all = 0u64;
    let mut size = size_of::<u64>();
    // SAFETY: the name ends in 0, and the number has the size that is given.
    unsafe {
        let to = (&raw mut all).cast();
        libc::sysctlbyname(
            c"hw.memsize".as_ptr(),
            to,
            &mut size,
            std::ptr::null_mut(),
            0,
        );
    }
    all
}

/// Tells of a page whose process has taken more than [`heavy`].
pub fn weigh(window: &WebviewWindow) -> tauri::Result<()> {
    let app = window.app_handle().clone();
    window.with_webview(move |w| {
        // SAFETY: Tauri gives the live web view, on the main thread.
        let view = unsafe { &*w.inner().cast::<WKWebView>() };
        let Some(pid) = process(view) else { return };
        // SAFETY: plain numbers, all zero is one of its values.
        let mut takes: libc::rusage_info_v0 = unsafe { std::mem::zeroed() };
        // SAFETY: the flavour is that of the structure, which lives through the call.
        let asked =
            unsafe { libc::proc_pid_rusage(pid, libc::RUSAGE_INFO_V0, (&raw mut takes).cast()) };
        if asked == 0 && takes.ri_phys_footprint > heavy() {
            shell::told(&app, Told::Floods);
        }
    })
}

/// Ends the process that draws the page now. Navigating away may leave one that hangs behind, at
/// full load beside whatever plays sound.
pub fn end_page(window: &WebviewWindow) -> tauri::Result<()> {
    window.with_webview(|w| {
        // SAFETY: Tauri gives the live web view, on the main thread.
        end(unsafe { &*w.inner().cast::<WKWebView>() });
    })
}

fn end(view: &WKWebView) {
    if let Some(pid) = process(view) {
        if let Ok(mut by_us) = BY_US.lock() {
            *by_us = Some(Instant::now());
        }
        // SAFETY: a signal to the web engine's process of our own view.
        unsafe { libc::kill(pid, libc::SIGKILL) };
    }
}

/// Stops the page on its way; the one in the window stays.
pub fn stop(window: &WebviewWindow) -> tauri::Result<()> {
    // SAFETY: Tauri gives the live web view, on the main thread.
    window.with_webview(|w| unsafe { (*w.inner().cast::<WKWebView>()).stopLoading() })
}

pub fn ask(window: &WebviewWindow, q: Question, answer: impl FnOnce(bool) + Send + 'static) {
    let answer = RefCell::new(Answer(Some(Box::new(answer))));
    let (Some(mtm), Ok(parent)) = (MainThreadMarker::new(), window.ns_window()) else {
        return;
    };
    let alert = NSAlert::new(mtm);
    alert.setMessageText(&NSString::from_str(&q.ask));
    alert.setInformativeText(&NSString::from_str(&q.about));
    // The first is Return's.
    alert.addButtonWithTitle(&NSString::from_str(q.no));
    alert.addButtonWithTitle(&NSString::from_str(q.yes));
    let done = RcBlock::new(move |response: NSModalResponse| {
        answer
            .borrow_mut()
            .give(response == NSAlertSecondButtonReturn);
    });
    // SAFETY: Tauri gives the live window, on the main thread.
    let parent = unsafe { &*parent.cast::<NSWindow>() };
    alert.beginSheetModalForWindow_completionHandler(parent, Some(&done));
}
