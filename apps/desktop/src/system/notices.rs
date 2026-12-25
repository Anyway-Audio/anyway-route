// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 Chase Fiore

//! macOS's notifications, which the person has to allow. The system asks once, whenever the app
//! first asks for it: here at the first start, not at the first loss, whose alert would wait behind
//! the question.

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

use crate::{note, shell};

/// Whether the person lets the app notify.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Alerts {
    /// Not asked yet.
    Open,
    Allowed,
    Refused,
}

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
        return shell::alerts(app, Alerts::Refused);
    };
    let app = app.clone();
    let done = RcBlock::new(move |settings: NonNull<UNNotificationSettings>| {
        // SAFETY: alive through the call.
        let status = unsafe { settings.as_ref() }.authorizationStatus();
        let alerts = match status {
            UNAuthorizationStatus::NotDetermined => Alerts::Open,
            UNAuthorizationStatus::Denied => Alerts::Refused,
            _ => Alerts::Allowed,
        };
        shell::alerts(&app, alerts);
    });
    center.getNotificationSettingsWithCompletionHandler(&done);
}

/// Has the system ask the person, and tells `shell::alerts`.
pub fn request(app: &AppHandle) {
    let Some(center) = center() else { return };
    let app = app.clone();
    let done = RcBlock::new(move |yes: Bool, error: *mut NSError| {
        // SAFETY: null, or alive through the call.
        if let Some(e) = unsafe { error.as_ref() } {
            note!(
                "macOS does not ask about alerts: {}",
                e.localizedDescription()
            );
        }
        let alerts = if yes.as_bool() {
            Alerts::Allowed
        } else {
            Alerts::Refused
        };
        shell::alerts(&app, alerts);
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
