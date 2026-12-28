// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 Chase Fiore

//! macOS's notifications, which the person has to allow. The system asks once, when the person has
//! pressed for it in the window (src/asks.rs): never by itself.

use block2::{Block, RcBlock};
use objc2::rc::Retained;
use objc2::runtime::{Bool, NSObject, NSObjectProtocol, ProtocolObject};
use objc2::{AllocAnyThread, DefinedClass, define_class, msg_send};
use objc2_foundation::{NSBundle, NSError, NSString, NSUUID};
use objc2_user_notifications::{
    UNAuthorizationOptions, UNAuthorizationStatus, UNMutableNotificationContent, UNNotification,
    UNNotificationPresentationOptions, UNNotificationRequest, UNNotificationResponse,
    UNNotificationSettings, UNUserNotificationCenter, UNUserNotificationCenterDelegate,
};
use std::ptr::NonNull;
use tauri::AppHandle;

use crate::core::alerts::{Answer, Says};
use crate::{note, shell};

define_class!(
    #[unsafe(super(NSObject))]
    #[ivars = AppHandle]
    struct Pressed;

    unsafe impl NSObjectProtocol for Pressed {}

    unsafe impl UNUserNotificationCenterDelegate for Pressed {
        #[unsafe(method(userNotificationCenter:willPresentNotification:withCompletionHandler:))]
        fn present(
            &self,
            _center: &UNUserNotificationCenter,
            _notification: &UNNotification,
            done: &Block<dyn Fn(UNNotificationPresentationOptions)>,
        ) {
            // With the app in front too: its window may be on another engine.
            done.call((
                UNNotificationPresentationOptions::Banner | UNNotificationPresentationOptions::List,
            ));
        }

        #[unsafe(method(userNotificationCenter:didReceiveNotificationResponse:withCompletionHandler:))]
        fn pressed(
            &self,
            _center: &UNUserNotificationCenter,
            _response: &UNNotificationResponse,
            done: &Block<dyn Fn()>,
        ) {
            shell::pressed(self.ivars());
            done.call(());
        }
    }
);

/// The system's center. None for a program outside a bundle, which it would end.
fn center() -> Option<Retained<UNUserNotificationCenter>> {
    NSBundle::mainBundle().bundleIdentifier()?;
    Some(UNUserNotificationCenter::currentNotificationCenter())
}

/// From now on a press on a notification opens the window.
pub fn hear_presses(app: &AppHandle) {
    let Some(center) = center() else { return };
    let ear = Pressed::alloc().set_ivars(app.clone());
    // SAFETY: NSObject's init.
    let ear: Retained<Pressed> = unsafe { msg_send![super(ear), init] };
    center.setDelegate(Some(ProtocolObject::from_ref(&*ear)));
    // The center does not hold its delegate; it is there for as long as the app runs.
    std::mem::forget(ear);
}

/// Looks up whether the app may notify, and tells `shell::alerts`.
pub fn look(app: &AppHandle) {
    let Some(center) = center() else {
        // In no bundle: this copy is never asked about.
        return shell::alerts(app, |a| a.answered(Answer::Error));
    };
    let app = app.clone();
    let done = RcBlock::new(move |settings: NonNull<UNNotificationSettings>| {
        // SAFETY: alive through the call.
        let status = unsafe { settings.as_ref() }.authorizationStatus();
        let says = match status {
            UNAuthorizationStatus::NotDetermined => Says::Open,
            UNAuthorizationStatus::Denied => Says::Off,
            _ => Says::Allowed,
        };
        shell::alerts(&app, |a| a.system_says(says));
    });
    center.getNotificationSettingsWithCompletionHandler(&done);
}

/// Has the system ask the person, who pressed for it, and tells `shell::alerts`.
pub fn request(app: &AppHandle) {
    let Some(center) = center() else {
        return shell::alerts(app, |a| a.answered(Answer::Error));
    };
    let app = app.clone();
    let done = RcBlock::new(move |yes: Bool, error: *mut NSError| {
        // SAFETY: null, or alive through the call.
        let error = unsafe { error.as_ref() };
        if let Some(e) = error {
            note!(
                "macOS does not ask about alerts: {}",
                e.localizedDescription()
            );
        }
        let answer = match (yes.as_bool(), error) {
            (true, _) => Answer::Yes,
            (false, None) => Answer::No,
            (false, Some(_)) => Answer::Error,
        };
        shell::alerts(&app, |a| a.answered(answer));
        // What the settings say is surer: an error is said of one turned off there too.
        look(&app);
    });
    center.requestAuthorizationWithOptions_completionHandler(UNAuthorizationOptions::Alert, &done);
}

/// Shows a notification; `done` hears whether the system took it.
pub fn show(title: &str, body: &str, done: impl FnOnce(bool) + Send + 'static) {
    let Some(center) = center() else {
        note!("notification not shown, the app is in no bundle: {title}: {body}");
        return done(false);
    };
    let content = UNMutableNotificationContent::new();
    content.setTitle(&NSString::from_str(title));
    content.setBody(&NSString::from_str(body));
    let id = NSUUID::UUID().UUIDString();
    let request = UNNotificationRequest::requestWithIdentifier_content_trigger(&id, &content, None);
    let done = std::cell::Cell::new(Some(done));
    let taken = RcBlock::new(move |error: *mut NSError| {
        // SAFETY: null, or alive through the call.
        let error = unsafe { error.as_ref() };
        if let Some(e) = error {
            note!("notification not shown: {}", e.localizedDescription());
        }
        if let Some(done) = done.take() {
            done(error.is_none());
        }
    });
    center.addNotificationRequest_withCompletionHandler(&request, Some(&taken));
}
