//! The networks this machine is on: which address to print, where to ask for a
//! hub, and which addresses are near (ADR-0052). Interfaces come from the
//! system through `if-addrs`; nothing here sends anything, except the one
//! `connect` on a UDP socket that only asks which way a packet would go.

use std::io;
use std::net::{
    IpAddr, Ipv4Addr, Ipv6Addr, SocketAddr, SocketAddrV4, SocketAddrV6, TcpListener, UdpSocket,
};

/// One address of one interface.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Face {
    pub name: String,
    pub ip: IpAddr,
    pub broadcast: Option<Ipv4Addr>,
    /// The interface number, which a link-local IPv6 address needs.
    pub index: Option<u32>,
}

/// The addresses of this machine's interfaces, loopback left out. Empty when
/// the system will not say, which every caller must be able to live with.
pub fn faces() -> Vec<Face> {
    let Ok(all) = if_addrs::get_if_addrs() else {
        return Vec::new();
    };
    all.into_iter()
        .filter(|i| !i.is_loopback())
        .map(|i| Face {
            broadcast: match &i.addr {
                if_addrs::IfAddr::V4(a) => a.broadcast,
                if_addrs::IfAddr::V6(_) => None,
            },
            ip: i.addr.ip(),
            name: i.name,
            index: i.index,
        })
        .collect()
}

/// A mobile data interface. A hub is never found there, and asking costs money.
fn is_mobile_data(name: &str) -> bool {
    ["rmnet", "r_rmnet", "ccmni", "pdp_ip", "wwan", "wwp"]
        .iter()
        .any(|p| name.starts_with(p))
}

/// A network that exists only inside this machine: containers and virtual
/// machines. Their addresses must not go in a link line.
fn is_virtual(name: &str) -> bool {
    [
        "docker", "veth", "br-", "virbr", "vmnet", "vboxnet", "podman", "cni", "lxc", "lxd",
    ]
    .iter()
    .any(|p| name.starts_with(p))
}

/// Is this an address on a network close by (this machine, the same link, a
/// private network or behind the same carrier box), and not out on the
/// internet?
pub fn is_near(ip: IpAddr) -> bool {
    match ip.to_canonical() {
        IpAddr::V4(v4) => {
            v4.is_loopback()
                || v4.is_private()
                || v4.is_link_local()
                // 100.64.0.0/10, shared by carriers and VPNs.
                || (v4.octets()[0] == 100 && (v4.octets()[1] & 0xc0) == 64)
        }
        IpAddr::V6(v6) => {
            v6.is_loopback() || v6.is_unicast_link_local() || (v6.segments()[0] & 0xfe00) == 0xfc00
        }
    }
}

/// The source address the system would use to reach a far address. Nothing is
/// sent.
fn routed(bind: &str, far: &str) -> Option<IpAddr> {
    let s = UdpSocket::bind(bind).ok()?;
    s.connect(far).ok()?;
    let ip = s.local_addr().ok()?.ip();
    (!ip.is_unspecified() && !ip.is_loopback()).then_some(ip)
}

/// The address other devices on this network most likely reach us at.
pub fn best_address() -> Option<IpAddr> {
    pick(
        &faces(),
        routed("0.0.0.0:0", "192.0.2.1:9"),
        routed("[::]:0", "[2001:db8::1]:9"),
    )
}

fn pick(faces: &[Face], routed4: Option<IpAddr>, routed6: Option<IpAddr>) -> Option<IpAddr> {
    let usable = |f: &&Face| !is_virtual(&f.name) && !is_mobile_data(&f.name);
    let private4 = |ip: IpAddr| matches!(ip, IpAddr::V4(v) if v.is_private());
    // The way out, when it is a home or office network. On a phone that shares
    // its mobile data as a hotspot the way out is the mobile data, which no
    // device in the room can reach, so that case falls through.
    if let Some(ip) = routed4.filter(|ip| private4(*ip))
        && !faces.iter().any(|f| f.ip == ip && !usable(&f))
    {
        return Some(ip);
    }
    if let Some(f) = faces.iter().filter(usable).find(|f| private4(f.ip)) {
        return Some(f.ip);
    }
    routed4.or(routed6).or_else(|| {
        faces
            .iter()
            .filter(usable)
            .find(|f| matches!(f.ip, IpAddr::V6(v) if !v.is_unicast_link_local()))
            .map(|f| f.ip)
    })
}

/// The addresses a pairing code lists (ADR-0053), most likely first: what a
/// device in the same room can reach. At most `most`.
pub fn room_addresses(most: usize) -> Vec<IpAddr> {
    in_the_room(&faces(), best_address(), most)
}

fn in_the_room(faces: &[Face], best: Option<IpAddr>, most: usize) -> Vec<IpAddr> {
    let mut out: Vec<IpAddr> = best.filter(|ip| is_near(*ip)).into_iter().collect();
    let usable = faces
        .iter()
        .filter(|f| !is_virtual(&f.name) && !is_mobile_data(&f.name));
    // Link-local addresses need a card number that means nothing elsewhere.
    let (v4, v6): (Vec<&Face>, Vec<&Face>) = usable
        .filter(|f| is_near(f.ip) && !matches!(f.ip, IpAddr::V6(v) if v.is_unicast_link_local()))
        .partition(|f| f.ip.is_ipv4());
    for f in v4.into_iter().chain(v6) {
        if !out.contains(&f.ip) {
            out.push(f.ip);
        }
    }
    out.truncate(most);
    out
}

/// Where a search for a hub goes on the networks this machine is on: the
/// broadcast address of each, and the all-nodes IPv6 group of each link. Every
/// IPv6 device is in that group already, so nobody has to join anything.
pub fn search_targets(port: u16) -> Vec<SocketAddr> {
    targets(&faces(), port)
}

fn targets(faces: &[Face], port: u16) -> Vec<SocketAddr> {
    let all_nodes = Ipv6Addr::new(0xff02, 0, 0, 0, 0, 0, 0, 1);
    let mut out = vec![SocketAddr::V4(SocketAddrV4::new(Ipv4Addr::BROADCAST, port))];
    for f in faces.iter().filter(|f| !is_mobile_data(&f.name)) {
        let target = match (f.ip, f.broadcast, f.index) {
            (IpAddr::V4(_), Some(b), _) => SocketAddr::V4(SocketAddrV4::new(b, port)),
            (IpAddr::V6(v6), _, Some(index)) if v6.is_unicast_link_local() => {
                SocketAddr::V6(SocketAddrV6::new(all_nodes, port, 0, index))
            }
            _ => continue,
        };
        if !out.contains(&target) {
            out.push(target);
        }
    }
    out
}

/// A listener for IPv6 only, so it can sit beside the IPv4 one on the same port
/// on every system.
#[cfg(unix)]
pub(crate) fn listen_v6_only(port: u16) -> io::Result<TcpListener> {
    let fd = v6_only(rustix::net::SocketType::STREAM)?;
    rustix::net::sockopt::set_socket_reuseaddr(&fd, true)?;
    rustix::net::bind(&fd, &any_v6(port))?;
    rustix::net::listen(&fd, 128)?;
    Ok(TcpListener::from(fd))
}

#[cfg(unix)]
pub(crate) fn udp_v6_only(port: u16) -> io::Result<UdpSocket> {
    let fd = v6_only(rustix::net::SocketType::DGRAM)?;
    rustix::net::bind(&fd, &any_v6(port))?;
    Ok(UdpSocket::from(fd))
}

#[cfg(unix)]
fn v6_only(kind: rustix::net::SocketType) -> io::Result<std::os::fd::OwnedFd> {
    let fd = rustix::net::socket(rustix::net::AddressFamily::INET6, kind, None)?;
    rustix::io::fcntl_setfd(&fd, rustix::io::FdFlags::CLOEXEC)?;
    rustix::net::sockopt::set_ipv6_v6only(&fd, true)?;
    Ok(fd)
}

// Windows gives an IPv6 socket to IPv6 only unless asked otherwise.
#[cfg(not(unix))]
pub(crate) fn listen_v6_only(port: u16) -> io::Result<TcpListener> {
    TcpListener::bind(any_v6(port))
}

#[cfg(not(unix))]
pub(crate) fn udp_v6_only(port: u16) -> io::Result<UdpSocket> {
    UdpSocket::bind(any_v6(port))
}

fn any_v6(port: u16) -> SocketAddr {
    SocketAddr::new(IpAddr::V6(Ipv6Addr::UNSPECIFIED), port)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn face(name: &str, ip: &str, broadcast: Option<&str>, index: u32) -> Face {
        Face {
            name: name.into(),
            ip: ip.parse().unwrap(),
            broadcast: broadcast.map(|b| b.parse().unwrap()),
            index: Some(index),
        }
    }

    fn ip(s: &str) -> Option<IpAddr> {
        Some(s.parse().unwrap())
    }

    #[test]
    fn near_means_not_out_on_the_internet() {
        for near in [
            "127.0.0.1",
            "192.168.43.1",
            "10.1.2.3",
            "172.16.0.9",
            "169.254.1.1",
            "100.64.0.1",
            "::1",
            "fe80::1",
            "fd12:3456::1",
            "::ffff:192.168.1.4",
        ] {
            assert!(is_near(near.parse().unwrap()), "{near}");
        }
        for far in [
            "8.8.8.8",
            "100.128.0.1",
            "2001:db8::1",
            "2a00::1",
            "::ffff:8.8.8.8",
        ] {
            assert!(!is_near(far.parse().unwrap()), "{far}");
        }
    }

    #[test]
    fn the_line_gets_the_home_network_not_mobile_data_or_a_container() {
        // A laptop with a container network: the way out is the Wi-Fi.
        let laptop = [
            face("docker0", "172.17.0.1", None, 2),
            face("wlan0", "192.168.1.5", None, 3),
        ];
        assert_eq!(pick(&laptop, ip("192.168.1.5"), None), ip("192.168.1.5"));
        // A phone that is the hotspot: the way out is mobile data, with a
        // private address of its own, which nobody in the room can reach.
        let phone = [
            face("rmnet_data0", "10.20.30.40", None, 2),
            face("ap0", "192.168.43.1", None, 3),
        ];
        assert_eq!(pick(&phone, ip("10.20.30.40"), None), ip("192.168.43.1"));
        // Nothing private at all: what the system would use.
        let bare = [face("eth0", "203.0.113.7", None, 2)];
        assert_eq!(pick(&bare, ip("203.0.113.7"), None), ip("203.0.113.7"));
        // IPv6 only.
        let v6 = [face("eth0", "2001:db8::5", None, 2)];
        assert_eq!(pick(&v6, None, None), ip("2001:db8::5"));
        assert_eq!(pick(&[], None, None), None);
    }

    /// G-533: the list must hold the IPv6 link-local addresses, or the search
    /// over IPv6 asks nobody. Checked where the system shows one.
    #[test]
    fn a_link_with_ipv6_is_listed() {
        let Ok(system) = std::fs::read_to_string("/proc/net/if_inet6") else {
            return; // No IPv6, or not Linux.
        };
        let has_one = system
            .lines()
            .any(|l| l.starts_with("fe80") && !l.trim_end().ends_with(" lo"));
        let listed = faces()
            .iter()
            .any(|f| matches!(f.ip, IpAddr::V6(v) if v.is_unicast_link_local()));
        assert!(!has_one || listed, "{:?}", faces());
    }

    #[test]
    fn a_pairing_code_lists_only_what_the_room_can_reach() {
        let f = [
            face("docker0", "172.17.0.1", None, 2),
            face("rmnet_data0", "10.20.30.40", None, 3),
            face("wlan0", "fe80::5", None, 4),
            face("wlan0", "fd00::5", None, 4),
            face("ap0", "192.168.43.1", None, 5),
            face("eth0", "203.0.113.7", None, 6),
        ];
        let got = in_the_room(&f, ip("10.20.30.40"), 4);
        let got: Vec<String> = got.iter().map(ToString::to_string).collect();
        // A carrier's address first only because the system routes by it;
        // nothing else of the carrier's, the container or the internet.
        assert_eq!(got, ["10.20.30.40", "192.168.43.1", "fd00::5"]);
        assert_eq!(in_the_room(&f, None, 1).len(), 1);
    }

    #[test]
    fn a_search_goes_to_every_network_but_mobile_data() {
        let f = [
            face("wlan0", "192.168.1.5", Some("192.168.1.255"), 3),
            face("wlan0", "fe80::5", None, 3),
            face("wlan0", "2001:db8::5", None, 3),
            face("rmnet0", "10.0.0.2", Some("10.0.0.255"), 4),
        ];
        let got: Vec<String> = targets(&f, 8787).iter().map(ToString::to_string).collect();
        assert_eq!(
            got,
            [
                "255.255.255.255:8787",
                "192.168.1.255:8787",
                "[ff02::1%3]:8787"
            ]
        );
    }
}
