// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at https://mozilla.org/MPL/2.0/.

//! The AES70 face of Cielo: the objects a controller talks to. The transport object holds the
//! subscriptions as endpoints of the standard class OcaMediaTransportApplication; the extension
//! object holds what the standard has no place for (fine states, the event history). Every
//! edit goes through the core, which saves it before it is answered. See docs/aes70.md.

pub mod adaptation;
pub mod extension;
pub mod transport;

use std::io;
use std::net::SocketAddr;
use std::sync::Arc;

use aes70_device::tcp::{serve_tcp, Server};
use aes70_device::{Device, DeviceInfo, Handle, Limits};

use crate::core::{lock, Notice, Shared};
pub use extension::{Extension, ORGANISATION_ID};
pub use transport::Transport;

/// The port controllers connect to when none is given.
pub const DEFAULT_PORT: u16 = 65000;

/// Rules this face follows that neither the AES70 model nor aes70-device settles, one entry
/// per rule; do not present them as settled.
pub const PROVISIONAL: &[&str] = &[
    "the extension's class ID is OcaAgent's (1.2), then 65535, then the reserved byte 0 and the three organisation ID bytes packed into two 16-bit fields, then the class index 1: the layout follows the model's OcaClassAuthorityID (sentinel, reserved, organisation ID); the sentinel value and the packing are not confirmed against the text of the standard",
    "ORGANISATION_ID (FF FF FF) is a placeholder, not registered with the IEEE",
    "the extension's member IDs (methods 3.1 and 3.2, property 3.1, event 3.1) and its wire layouts are Cielo's own",
    "the adaptation data format \"cielo-stream 1\" is Cielo's own, not taken from AES70's AES67 adaptation",
    "the transport object answers GetOwner and GetPath as aes70-device's agents do: the block holding it (the root block, 100), and a path from the root block's member down that leaves the root block out",
    "ErrorHalt's error codes are Cielo's own: 1 a name conflict, 2 a format the engine cannot play",
    "a second path's endpoint reads NotReady: only the first path is run",
    "an endpoint's counter set ID is its endpoint ID as four big-endian bytes; its counters have IDs 1 to 4",
    "ResetEndpointCounterSet resets the whole set and does not use its second input",
    "the controller port is 65000 by default, as Primo Mobile's virtual amp",
];

/// A clock giving (now_ms, unix_ms): the engine's monotonic milliseconds and the wall clock.
pub type Clock = Arc<dyn Fn() -> (u64, u64) + Send + Sync>;

/// The device and its two objects.
pub struct Face {
    pub device: Device,
    pub transport: Handle<Transport>,
    pub extension: Handle<Extension>,
}

/// Builds the device: device manager named from the patch, model "Cielo engine", manufacturer
/// "Cielo", version = the crate's.
pub fn build(core: Shared, clock: Clock) -> Face {
    let name = lock(&core).patch().name.clone();
    let info = DeviceInfo {
        model: "Cielo engine".into(),
        manufacturer: "Cielo".into(),
        name,
        version: env!("CARGO_PKG_VERSION").into(),
        ..DeviceInfo::default()
    };
    let mut device = Device::new(info, Limits::default());
    hold_device_name(&mut device);
    let root = device.root();
    let transport = device
        .add(root, transport::ROLE, Transport::new(core.clone(), clock))
        .expect("a new device's root block takes members");
    let extension = device
        .add(root, extension::ROLE, Extension::new(core))
        .expect("a new device's root block takes members");
    Face {
        device,
        transport,
        extension,
    }
}

/// The device name is the patch's name, and the library's device manager would change it in
/// memory only, answering OK: saved nowhere. It offers no way to route SetDeviceName through
/// the core, so an internal session (one of the device's sessions) holds the device manager
/// locked against writing: SetDeviceName answers Locked, and every Get still answers.
fn hold_device_name(device: &mut Device) {
    use aes70_device::model::object_numbers::DEVICE_MANAGER;
    use aes70_device::model::oca_root::SET_LOCK_NO_WRITE;
    use aes70_device::ocp1::{encode_pdu, Command, Pdu};
    device.set_lockable(DEVICE_MANAGER, true);
    let session = device
        .connect(0)
        .expect("a new device has room for a session");
    let mut buf = Vec::new();
    let mut pdu = Vec::new();
    let command = Command::with_params(1, DEVICE_MANAGER, SET_LOCK_NO_WRITE, &(), &mut buf)
        .expect("a command without parameters encodes");
    encode_pdu(
        &Pdu::Commands {
            response_required: true,
            messages: vec![command],
        },
        &mut pdu,
    )
    .expect("one command encodes");
    device.receive(session, &pdu, 0);
    // The answer is not read; nothing else is ever queued for this session.
    let mut answer = Vec::new();
    device.transmit(session, &mut answer);
}

/// Tells subscribed controllers what the notices say (property changes on the transport object
/// and the extension, the history event). The core is locked only to take the notices and read
/// what they point at, never while the device is called. A value already raised, by a
/// controller's own edit or an earlier announce, is not raised again.
pub fn announce(device: &mut Device, face: (Handle<Transport>, Handle<Extension>), core: &Shared) {
    let (transport, extension) = face;
    let since = device.with(extension, |x, _| x.told_seq());
    let (shown, lines) = {
        let mut core = lock(core);
        let notices = core.take_notices();
        let changed = notices
            .iter()
            .any(|n| matches!(n, Notice::Endpoints | Notice::Status(_)));
        let shown = changed.then(|| {
            (
                transport::endpoints(&core),
                transport::statuses(&core),
                extension::states(&core),
            )
        });
        let lines: Vec<_> = if notices.iter().any(|n| matches!(n, Notice::History(_))) {
            core.history()
                .since(since)
                .iter()
                .map(extension::history_entry)
                .collect()
        } else {
            Vec::new()
        };
        (shown, lines)
    };
    let states = match shown {
        Some((endpoints, statuses, states)) => {
            device.with(transport, |t, cx| t.tell(cx, endpoints, statuses));
            Some(states)
        }
        None => None,
    };
    if states.is_some() || !lines.is_empty() {
        device.with(extension, |x, cx| x.tell(cx, states, lines));
    }
}

/// Serves it; returns the server to run and a function the engine calls when notices wait (it
/// wakes a task that calls announce through DeviceHandle::with). Must be called inside a tokio
/// runtime, which runs that task.
pub async fn serve(
    face: Face,
    core: Shared,
    addr: SocketAddr,
) -> io::Result<(Server, Box<dyn Fn() + Send>)> {
    let Face {
        device,
        transport,
        extension,
    } = face;
    let (server, handle) = serve_tcp(device, addr).await?;
    let wake = Arc::new(tokio::sync::Notify::new());
    let woken = wake.clone();
    tokio::spawn(async move {
        loop {
            woken.notified().await;
            let core = core.clone();
            let told = handle
                .with(move |d| announce(d, (transport, extension), &core))
                .await;
            // The server has stopped.
            if told.is_none() {
                break;
            }
        }
    });
    // What waited before the server started is told once it runs.
    wake.notify_one();
    Ok((server, Box::new(move || wake.notify_one())))
}

#[cfg(test)]
mod tests;
