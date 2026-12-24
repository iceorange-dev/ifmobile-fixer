//! The other end of the WireGuard tunnel that leads back to this phone.
//!
//! iOS turns away connections to its device services that come from the phone
//! itself. WireGuard therefore sends everything for 10.7.0.1 to this app
//! (ios-app/ifmobile.conf), which swaps the source and destination address and
//! sends it back: the services see a connection from 10.7.0.1. Nothing leaves
//! the phone, so the keys protect nothing. They are the ones SideStore
//! publishes, which makes an existing SideStore tunnel work as well.

use base64::{engine::general_purpose::STANDARD, Engine};
use boringtun::noise::{Tunn, TunnResult};
use boringtun::x25519::{PublicKey, StaticSecret};
use std::io;
use std::net::{IpAddr, Ipv4Addr, UdpSocket};
use std::sync::Once;
use std::time::Duration;

/// The phone's address inside the tunnel.
pub(crate) const PHONE: Ipv4Addr = Ipv4Addr::new(10, 7, 0, 1);
const ENDPOINT: (Ipv4Addr, u16) = (Ipv4Addr::LOCALHOST, 51820);
const PRIVATE_KEY: &str = "UI+sCDEketXDq6vOAidLe0mYiHogMh1TA2zg3CqlxEA=";
const WIREGUARD_KEY: &str = "ow01dGyrgRSrjln9bGb6fx0FwY5XKSVMTaoKQ2GDSkM=";
/// Larger than any datagram of the tunnel.
const SIZE: usize = 2048;

/// One end of the tunnel, or `None` if a key is not 32 bytes of base64.
fn end(private: &str, peer: &str) -> Option<Tunn> {
    let key = |text| <[u8; 32]>::try_from(STANDARD.decode(text).ok()?).ok();
    let (private, peer) = (StaticSecret::from(key(private)?), PublicKey::from(key(peer)?));
    Some(Tunn::new(private, peer, None, None, 0, None))
}

/// Answers one datagram from WireGuard.
fn answer(tunnel: &mut Tunn, datagram: &[u8], mut send: impl FnMut(&[u8])) {
    let (mut buffer, mut back) = ([0; SIZE], [0; SIZE]);
    // Tells the tunnel the time; what it would send by itself can wait.
    let _ = tunnel.update_timers(&mut buffer);
    let mut result = tunnel.decapsulate(None, datagram, &mut buffer);
    if let TunnResult::WriteToTunnelV4(packet, _) = result {
        // No checksum depends on the order of the two addresses.
        let Some(addresses) = packet.get_mut(12..20) else { return };
        addresses.rotate_left(4);
        result = tunnel.encapsulate(packet, &mut back);
    } else if let TunnResult::Err(_) = result {
        // WireGuard still uses the keys of an earlier run of this app.
        result = tunnel.format_handshake_initiation(&mut back, false);
    }
    if let TunnResult::WriteToNetwork(datagram) = result {
        send(datagram);
    }
}

fn serve() -> io::Result<()> {
    let socket = UdpSocket::bind(ENDPOINT)?;
    let mut tunnel = end(PRIVATE_KEY, WIREGUARD_KEY).ok_or(io::ErrorKind::InvalidData)?;
    let mut datagram = [0; SIZE];
    loop {
        let (size, wireguard) = socket.recv_from(&mut datagram)?;
        answer(&mut tunnel, datagram.get(..size).unwrap_or_default(), |d| {
            drop(socket.send_to(d, wireguard));
        });
    }
}

/// Answers WireGuard for as long as the app runs.
pub(crate) fn start() {
    static STARTED: Once = Once::new();
    STARTED.call_once(|| {
        std::thread::spawn(|| loop {
            // Ends when iOS takes the socket of the suspended app, or while
            // another app with the same tunnel answers.
            drop(serve());
            std::thread::sleep(Duration::from_secs(1));
        });
    });
}

/// Whether a tunnel to 10.7.0.1 is on: the phone then has an address next to
/// it. Sends nothing.
pub(crate) fn is_on() -> bool {
    let own = UdpSocket::bind((Ipv4Addr::UNSPECIFIED, 0))
        .and_then(|socket| socket.connect((PHONE, 9)).and_then(|()| socket.local_addr()));
    matches!(own.map(|a| a.ip()), Ok(IpAddr::V4(ip)) if ip.octets().starts_with(&[10, 7, 0]))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn setting(name: &str) -> &'static str {
        let mut lines = include_str!("../../ios-app/ifmobile.conf").lines();
        let value = lines.find_map(|line| line.strip_prefix(name)?.strip_prefix(" = "));
        value.unwrap()
    }
    /// Sends one packet from WireGuard and returns what comes back out of it.
    fn echo(wireguard: &mut Tunn, app: &mut Tunn, packet: &[u8]) -> Option<Vec<u8>> {
        let mut buffer = [0; SIZE];
        let TunnResult::WriteToNetwork(first) = wireguard.encapsulate(packet, &mut buffer) else {
            return None;
        };
        let mut to_app = vec![first.to_vec()];
        while let Some(datagram) = to_app.pop() {
            let mut answers = vec![];
            answer(app, &datagram, |d| answers.push(d.to_vec()));
            // An empty datagram asks WireGuard for packets it had to hold back.
            for datagram in answers.into_iter().chain([vec![]]) {
                match wireguard.decapsulate(None, &datagram, &mut buffer) {
                    TunnResult::WriteToTunnelV4(packet, _) => return Some(packet.to_vec()),
                    TunnResult::WriteToNetwork(d) => to_app.push(d.to_vec()),
                    TunnResult::Done | TunnResult::Err(_) | TunnResult::WriteToTunnelV6(..) => {}
                }
            }
        }
        None
    }

    #[test]
    fn the_configuration_leads_back_to_the_phone() {
        assert_eq!(setting("Endpoint"), format!("{}:{}", ENDPOINT.0, ENDPOINT.1));
        assert_eq!(setting("AllowedIPs"), format!("{PHONE}/32"));
        let mut wireguard = end(setting("PrivateKey"), setting("PublicKey")).unwrap();
        let start = || end(PRIVATE_KEY, WIREGUARD_KEY).unwrap();
        let header = |from: [u8; 4], to: [u8; 4]| {
            let mut packet = vec![0x45, 0, 0, 40, 0, 0, 0, 0, 64, 6, 0, 0];
            packet.extend([from, to].concat());
            packet.resize(40, 7);
            packet
        };
        let (sent, back) =
            (header([10, 7, 0, 10], PHONE.octets()), header(PHONE.octets(), [10, 7, 0, 10]));
        let mut app = start();
        assert_eq!(echo(&mut wireguard, &mut app, &sent).as_ref(), Some(&back));
        assert_eq!(echo(&mut wireguard, &mut app, &sent).as_ref(), Some(&back));
        // A new run of the app does not know the keys WireGuard still uses.
        let mut app = start();
        assert_eq!(echo(&mut wireguard, &mut app, &sent), None);
        assert_eq!(echo(&mut wireguard, &mut app, &sent), Some(back));
    }
}
