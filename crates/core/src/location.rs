//! This device's location: which network it is currently on.
//!
//! Detected by matching local IPs against the LAN network CIDRs in the topology.
//! `--at` / `SSHSYNC_AT` still work as an override.

use std::net::IpAddr;

use crate::topology::{OUTSIDE, Topology};

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Source {
    /// Set via `--at` / `SSHSYNC_AT`.
    Manual,
    /// This IP matches the network's CIDR.
    Detected(IpAddr),
    /// No IP matches any network: treated as outside.
    NoMatch,
    /// No LAN network has a CIDR, so detection is impossible.
    Unknown,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Location {
    /// Network id, [`OUTSIDE`], or `None` if unknown.
    pub net: Option<String>,
    pub source: Source,
}

impl Location {
    pub fn at(&self) -> Option<&str> {
        self.net.as_deref()
    }
}

/// IPs of all active non-loopback interfaces.
///
/// In WSL this only sees the Windows LAN IP with `networkingMode=mirrored`;
/// in NAT mode only the virtual WSL IP is visible.
pub fn local_ips() -> Vec<IpAddr> {
    if_addrs::get_if_addrs()
        .map(|v| {
            v.into_iter()
                .filter(|i| !i.is_loopback())
                .map(|i| i.ip())
                .collect()
        })
        .unwrap_or_default()
}

/// Resolve the location. `manual` (other than `"auto"`) always wins.
pub fn resolve(t: &Topology, manual: Option<&str>, ips: &[IpAddr]) -> Location {
    if let Some(m) = manual.filter(|m| !m.eq_ignore_ascii_case("auto")) {
        return Location {
            net: Some(m.to_string()),
            source: Source::Manual,
        };
    }
    if !t.detectable() {
        return Location {
            net: None,
            source: Source::Unknown,
        };
    }
    match t.locate(ips) {
        Some((id, ip)) => Location {
            net: Some(id.to_string()),
            source: Source::Detected(ip),
        },
        None => Location {
            net: Some(OUTSIDE.to_string()),
            source: Source::NoMatch,
        },
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::topology::Net;

    fn topo() -> Topology {
        let mut t = Topology::default();
        t.nets.insert(
            "home".into(),
            Net {
                cidr: Some("192.168.1.0/24".into()),
                ..Net::default()
            },
        );
        t
    }

    #[test]
    fn manual_wins_then_detect_then_outside() {
        let t = topo();
        let home: IpAddr = "192.168.1.7".parse().unwrap();
        let cafe: IpAddr = "10.9.9.9".parse().unwrap();
        assert_eq!(resolve(&t, Some("office"), &[home]).source, Source::Manual);
        assert_eq!(
            resolve(&t, Some("auto"), &[home]),
            Location {
                net: Some("home".into()),
                source: Source::Detected(home)
            }
        );
        assert_eq!(resolve(&t, None, &[cafe]).at(), Some(OUTSIDE));
        assert_eq!(
            resolve(&Topology::default(), None, &[home]).source,
            Source::Unknown
        );
    }
}
