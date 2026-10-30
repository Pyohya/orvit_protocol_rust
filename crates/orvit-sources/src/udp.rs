//! UDP helpers shared by the listeners.

use std::io;
use std::net::{IpAddr, Ipv4Addr, SocketAddr, UdpSocket};
use std::time::Duration;

use socket2::{Domain, Protocol, Socket, Type};

/// Binds a receive socket with a short read timeout so the loop can notice `stop`.
pub fn bind_listener(ip: Option<IpAddr>, port: u16) -> io::Result<UdpSocket> {
    let ip = ip.unwrap_or(IpAddr::V4(Ipv4Addr::UNSPECIFIED));
    let sock = Socket::new(Domain::for_address(SocketAddr::new(ip, port)), Type::DGRAM, Some(Protocol::UDP))?;
    // A big receive buffer rides out short engine stalls without kernel drops.
    let _ = sock.set_recv_buffer_size(4 << 20);
    sock.bind(&SocketAddr::new(ip, port).into())?;
    let sock: UdpSocket = sock.into();
    sock.set_read_timeout(Some(Duration::from_millis(100)))?;
    Ok(sock)
}

pub enum Recv {
    Data(usize, SocketAddr),
    /// Timeout or a transient error worth ignoring.
    Idle,
    Fatal(io::Error),
}

/// `recv_from` that treats timeouts and `WSAECONNRESET` as idle. Windows reports a send to
/// a closed port (a FaceMotion3D request to a phone that's off) as an error on the next
/// receive.
pub fn recv(sock: &UdpSocket, buf: &mut [u8]) -> Recv {
    match sock.recv_from(buf) {
        Ok((n, from)) => Recv::Data(n, from),
        Err(e) => match e.kind() {
            io::ErrorKind::WouldBlock
            | io::ErrorKind::TimedOut
            | io::ErrorKind::ConnectionReset
            | io::ErrorKind::ConnectionRefused
            | io::ErrorKind::Interrupted => Recv::Idle,
            _ if e.raw_os_error() == Some(10040) => Recv::Idle, // WSAEMSGSIZE: oversized datagram
            _ => Recv::Fatal(e),
        },
    }
}

/// Human-readable explanation for common bind failures.
pub fn bind_hint(e: &io::Error, port: u16) -> String {
    match e.kind() {
        io::ErrorKind::AddrInUse => format!("port {port} is already in use by another program"),
        io::ErrorKind::PermissionDenied => format!("port {port}: access denied (firewall or reserved port)"),
        _ => format!("port {port}: {e}"),
    }
}

/// IPv4 addresses of this machine, for the UI ("send to this PC's IP").
pub fn local_ipv4() -> Vec<Ipv4Addr> {
    // Connecting a UDP socket picks the outbound interface without sending anything.
    let mut out = Vec::new();
    for probe in ["8.8.8.8:80", "192.168.0.1:80", "10.0.0.1:80"] {
        if let Ok(s) = UdpSocket::bind("0.0.0.0:0")
            && s.connect(probe).is_ok()
            && let Ok(SocketAddr::V4(a)) = s.local_addr()
            && !a.ip().is_unspecified()
            && !out.contains(a.ip())
        {
            out.push(*a.ip());
        }
    }
    out
}
