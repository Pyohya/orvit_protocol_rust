use std::io;
use std::net::{IpAddr, Ipv4Addr, SocketAddr, UdpSocket};
use std::time::Instant;

/// 송신 소켓 하나의 카운터. 엔진 스레드가 telemetry로 복사해 간다.
#[derive(Debug, Clone, Default)]
pub struct SenderStats {
    pub datagrams: u64,
    pub bytes: u64,
    pub errors: u64,
    pub last_error: Option<String>,
}

/// connect 안 한 UDP 소켓 하나로 대상 여러 곳에 datagram을 뿌린다.
pub struct UdpSender {
    socket: UdpSocket,
    stats: SenderStats,
    last_error_log: Option<Instant>,
}

impl UdpSender {
    pub fn bind(local: Option<IpAddr>) -> io::Result<Self> {
        let ip = local.unwrap_or(IpAddr::V4(Ipv4Addr::UNSPECIFIED));
        let socket = UdpSocket::bind(SocketAddr::new(ip, 0))?;
        // actor 여럿이 여러 포트로 한꺼번에 보낼 때 몰리는 양을 버티려고 send buffer를 키운다
        let sock2 = socket2::SockRef::from(&socket);
        let _ = sock2.set_send_buffer_size(1 << 20);
        let _ = socket.set_broadcast(true);
        Ok(Self { socket, stats: SenderStats::default(), last_error_log: None })
    }

    pub fn local_addr(&self) -> io::Result<SocketAddr> {
        self.socket.local_addr()
    }

    pub fn stats(&self) -> &SenderStats {
        &self.stats
    }

    pub fn send(&mut self, datagram: &[u8], targets: &[SocketAddr]) {
        for target in targets {
            self.send_one(datagram, *target);
        }
    }

    pub fn send_one(&mut self, datagram: &[u8], target: SocketAddr) {
        match self.socket.send_to(datagram, target) {
            Ok(n) => {
                self.stats.datagrams += 1;
                self.stats.bytes += n as u64;
            }
            Err(e) => {
                self.stats.errors += 1;
                // UDP에선 대상 없음, 버퍼 꽉 참이 잠깐씩 나는 게 보통이다. 수신 측이 꺼져 있으면
                // 로그가 넘치니까 5초에 한 번만 남긴다.
                let now = Instant::now();
                if self.last_error_log.is_none_or(|t| now.duration_since(t).as_secs() >= 5) {
                    self.last_error_log = Some(now);
                    tracing::warn!(%target, error = %e, "VMC를 보낼 수 없어요");
                }
                self.stats.last_error = Some(format!("{target}: {e}"));
            }
        }
    }
}
