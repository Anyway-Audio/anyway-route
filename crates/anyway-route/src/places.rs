// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 Chase Fiore

//! The places of computers on the network (docs/design/replace-computer.md): an engine asked for its
//! place, asked whether it plays there, and whether anybody sends where a computer's sends went. Each
//! call is one connection over TCP, from the engine's interface, and is over in [`ASK`].

use std::collections::BTreeSet;
use std::net::{IpAddr, Ipv4Addr, SocketAddr};
use std::time::Duration;

use anyway_control_client::model::OcaLongBlob;
use anyway_control_client::ocp1::Params;
use anyway_control_client::{Call, Caller};
use anyway_control_net::controller::Client;
use anyway_route_core::control::face::numbers::{device, engine as en, objects, routes as rt};
use anyway_route_core::control::face::wire::{PlaceEntry, PlaceStateEntry};

use crate::peers::connect;

/// How long an engine has to answer, its connection with it.
pub const ASK: Duration = Duration::from_secs(1);
/// How long it has to give its place and its document: up to a megabyte.
const READ: Duration = Duration::from_secs(5);

/// What is at an address where a device ID was announced.
#[derive(Clone, Debug, PartialEq)]
pub enum There {
    /// Nobody answers.
    Nobody,
    /// A device that answers and does not say which place it has (an older version).
    Unsaid,
    /// An engine, and which run of the program it is.
    Engine(PlaceStateEntry, [u8; 16]),
}

/// Asks the device at `at` which place it has.
pub async fn ask(local: Ipv4Addr, at: SocketAddr) -> There {
    let asked = async {
        let client = connect(local, at).await?;
        let state = Call::new(objects::ROUTES, rt::GET_PLACE_STATE, &(), |n, bytes| {
            <(PlaceStateEntry,) as Params>::decode_params(n, bytes).map(|(s,)| s)
        });
        let there = match client.call(state).await {
            Ok(state) => {
                let run = Call::new(objects::DEVICE, device::GET_INSTANCE, &(), |n, bytes| {
                    <([u8; 16],) as Params>::decode_params(n, bytes).map(|(i,)| i)
                });
                There::Engine(state, client.call(run).await.unwrap_or_default())
            }
            // It spoke: only a device that is there refuses.
            Err(e) if e.refusal().is_some() => There::Unsaid,
            Err(_) => There::Nobody,
        };
        client.close();
        Some(there)
    };
    let there = tokio::time::timeout(ASK, asked).await;
    there.ok().flatten().unwrap_or(There::Nobody)
}

/// An engine's place, and the document of the Dante output blocks it holds. None: it gives none.
pub async fn read(local: Ipv4Addr, at: SocketAddr) -> Option<(PlaceEntry, Option<String>)> {
    let read = async {
        let client = connect(local, at).await?;
        let read = read_by(&client).await;
        client.close();
        read
    };
    tokio::time::timeout(READ, read).await.ok().flatten()
}

async fn read_by(client: &Client) -> Option<(PlaceEntry, Option<String>)> {
    let place = Call::new(objects::ROUTES, rt::GET_PLACE, &(), |n, bytes| {
        <(PlaceEntry,) as Params>::decode_params(n, bytes).map(|(p,)| p)
    });
    let place = client.call(place).await.ok()?;
    let lines = Call::new(objects::ENGINE, en::GET_DANTE_DOCUMENT, &(), |n, bytes| {
        <(OcaLongBlob,) as Params>::decode_params(n, bytes).map(|(b,)| b)
    });
    let lines = client.call(lines).await.ok();
    let lines = lines.and_then(|OcaLongBlob(b)| String::from_utf8(b).ok());
    Some((place, lines.filter(|l| !l.is_empty())))
}

/// Whether anybody sends to one of `groups` within `wait`: the address of the first one heard.
/// `known` are the addresses of other devices that are there: a stand-in sends where the one it
/// stands in for did, and is not that one.
pub async fn heard(
    local: Ipv4Addr,
    groups: &[(Ipv4Addr, u16)],
    known: &BTreeSet<Ipv4Addr>,
    wait: Duration,
) -> Option<Ipv4Addr> {
    let (tell, mut told) = tokio::sync::mpsc::unbounded_channel();
    let mut tasks = Vec::new();
    for &(group, port) in groups.iter().filter(|(g, _)| g.is_multicast()) {
        let Ok(socket) = join(local, group, port) else {
            continue;
        };
        let (tell, known) = (tell.clone(), known.clone());
        tasks.push(tokio::spawn(async move {
            let mut packet = [0; 2048];
            // An error is of one packet (longer than the buffer, on Windows) or of the socket.
            while let Ok((_, from)) = socket.recv_from(&mut packet).await {
                if let IpAddr::V4(from) = from.ip() {
                    if from != local && !known.contains(&from) {
                        let _ = tell.send(from);
                        break;
                    }
                }
            }
        }));
    }
    drop(tell);
    // Every sender dropped (no group could be joined): the wait is over at once.
    let first = tokio::time::timeout(wait, told.recv()).await.ok().flatten();
    tasks.iter().for_each(|t| t.abort());
    first
}

fn join(local: Ipv4Addr, group: Ipv4Addr, port: u16) -> std::io::Result<tokio::net::UdpSocket> {
    use socket2::{Domain, Protocol, Socket, Type};
    let socket = Socket::new(Domain::IPV4, Type::DGRAM, Some(Protocol::UDP))?;
    socket.set_reuse_address(true)?;
    #[cfg(all(unix, not(target_os = "solaris")))]
    socket.set_reuse_port(true)?;
    socket.set_nonblocking(true)?;
    // Bound to the group, where a system allows it, a socket hears no other group that this
    // computer has joined. Windows gives a socket only the groups it joined itself.
    let to = if cfg!(windows) {
        Ipv4Addr::UNSPECIFIED
    } else {
        group
    };
    socket.bind(&SocketAddr::from((to, port)).into())?;
    socket.join_multicast_v4(&group, &local)?;
    tokio::net::UdpSocket::from_std(socket.into())
}
