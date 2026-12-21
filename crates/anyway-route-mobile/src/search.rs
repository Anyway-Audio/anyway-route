// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 Chase Fiore

//! Finding engines with no Bonjour (a network that does not carry multicast to the phone, as
//! many Wi-Fi networks do not): the name `anyway.local` by the system's resolver (the engine
//! that claims it, where mDNS works), then each address of the phone's own /24 tried on the
//! AES70 port, [`AT_ONCE`] at a time. What answers is mirrored, and from it the devices it
//! found.

use std::net::Ipv4Addr;
use std::time::Duration;

/// The name an engine claims on the network (Route docs/aes70.md, "anyway.local").
pub const WELL_KNOWN: &str = "anyway.local";

/// How long the name may take to resolve.
pub const NAME_WAIT: Duration = Duration::from_secs(2);

/// How long one address may take to answer.
pub const TRY_WAIT: Duration = Duration::from_millis(600);

/// The most addresses tried at once.
pub const AT_ONCE: usize = 32;

/// The addresses tried from `own`: the rest of its /24 (not the network's nor the broadcast
/// address), nearest first. None for an address no other device can share (loopback,
/// link-local, unspecified).
pub fn targets(own: Ipv4Addr) -> Vec<Ipv4Addr> {
    if own.is_loopback() || own.is_link_local() || own.is_unspecified() || own.is_multicast() {
        return Vec::new();
    }
    let [a, b, c, d] = own.octets();
    let mut out: Vec<Ipv4Addr> = (1..=254u8)
        .filter(|&h| h != d)
        .map(|h| Ipv4Addr::new(a, b, c, h))
        .collect();
    out.sort_by_key(|x| (i16::from(x.octets()[3]) - i16::from(d)).abs());
    out
}

/// Each of `hosts` that answers on `port` within [`TRY_WAIT`], [`AT_ONCE`] at a time,
/// handed to `found` as it answers.
pub async fn sweep(
    hosts: Vec<Ipv4Addr>,
    port: u16,
    found: impl Fn(Ipv4Addr) + Send + Sync + 'static,
) {
    let found = std::sync::Arc::new(found);
    let room = std::sync::Arc::new(tokio::sync::Semaphore::new(AT_ONCE));
    let mut tries = tokio::task::JoinSet::new();
    for host in hosts {
        let Ok(permit) = room.clone().acquire_owned().await else {
            break;
        };
        let found = found.clone();
        tries.spawn(async move {
            let open =
                tokio::time::timeout(TRY_WAIT, tokio::net::TcpStream::connect((host, port))).await;
            drop(permit);
            if let Ok(Ok(stream)) = open {
                drop(stream);
                found(host);
            }
        });
    }
    while tries.join_next().await.is_some() {}
}

/// The IPv4 addresses `anyway.local` resolves to by the system's resolver, within
/// [`NAME_WAIT`]; none when it does not.
pub async fn well_known(port: u16) -> Vec<Ipv4Addr> {
    let lookup = tokio::net::lookup_host((WELL_KNOWN, port));
    match tokio::time::timeout(NAME_WAIT, lookup).await {
        Ok(Ok(addrs)) => addrs
            .filter_map(|a| match a.ip() {
                std::net::IpAddr::V4(v4) => Some(v4),
                std::net::IpAddr::V6(_) => None,
            })
            .collect(),
        _ => Vec::new(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_rest_of_the_phones_24_is_tried_nearest_first() {
        let t = targets(Ipv4Addr::new(192, 0, 2, 10));
        assert_eq!(t.len(), 253);
        assert!(
            !t.contains(&Ipv4Addr::new(192, 0, 2, 10)),
            "not the phone's own"
        );
        assert!(!t.contains(&Ipv4Addr::new(192, 0, 2, 0)));
        assert!(!t.contains(&Ipv4Addr::new(192, 0, 2, 255)));
        assert_eq!(
            &t[..2],
            [Ipv4Addr::new(192, 0, 2, 9), Ipv4Addr::new(192, 0, 2, 11)]
        );
        assert!(t.iter().all(|a| a.octets()[..3] == [192, 0, 2]));
    }

    #[test]
    fn no_addresses_from_one_no_other_device_shares() {
        assert!(targets(Ipv4Addr::LOCALHOST).is_empty());
        assert!(targets(Ipv4Addr::new(169, 254, 1, 2)).is_empty());
        assert!(targets(Ipv4Addr::UNSPECIFIED).is_empty());
    }

    #[test]
    fn only_what_answers_is_found() {
        let rt = tokio::runtime::Builder::new_current_thread()
            .enable_all()
            .build()
            .unwrap();
        rt.block_on(async {
            let listener = tokio::net::TcpListener::bind((Ipv4Addr::LOCALHOST, 0))
                .await
                .unwrap();
            let port = listener.local_addr().unwrap().port();
            let got = std::sync::Arc::new(std::sync::Mutex::new(Vec::new()));
            let into = got.clone();
            sweep(
                vec![Ipv4Addr::new(127, 0, 0, 1), Ipv4Addr::new(192, 0, 2, 1)],
                port,
                move |h| into.lock().unwrap().push(h),
            )
            .await;
            assert_eq!(*got.lock().unwrap(), [Ipv4Addr::LOCALHOST]);
        });
    }
}
