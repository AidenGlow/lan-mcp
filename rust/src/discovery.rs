//! 仅在配对窗口期间发出一条固定公告；主控端只收听，不发送探测包。
use socket2::{Domain, Protocol, Socket, Type};
use std::{
    collections::BTreeMap,
    io,
    net::{Ipv4Addr, SocketAddr, SocketAddrV4, UdpSocket},
    ptr::null,
    sync::{
        Arc,
        atomic::{AtomicBool, Ordering},
        mpsc,
    },
    thread,
    time::{Duration, Instant},
};
use windows_sys::Win32::{
    Foundation::ERROR_BUFFER_OVERFLOW,
    NetworkManagement::{IpHelper::*, Ndis::IfOperStatusUp},
    Networking::WinSock::{AF_INET, SOCKADDR_IN},
};
const GROUP: Ipv4Addr = Ipv4Addr::new(239, 255, 43, 76);
const PORT: u16 = 43762;
const BEACON: &[u8] = b"RemoteMCP/3 waiting";
pub fn interfaces() -> Vec<Ipv4Addr> {
    let mut list = vec![];
    let mut needed = 16 * 1024u32;
    let flags = GAA_FLAG_SKIP_ANYCAST
        | GAA_FLAG_SKIP_MULTICAST
        | GAA_FLAG_SKIP_DNS_SERVER
        | GAA_FLAG_SKIP_FRIENDLY_NAME;
    for _ in 0..3 {
        if needed > 8 * 1024 * 1024 {
            break;
        }
        let mut buf = vec![0u64; (needed as usize).div_ceil(8)];
        let mut it = buf.as_mut_ptr().cast::<IP_ADAPTER_ADDRESSES_LH>();
        // SAFETY: 8 字节对齐的缓冲区在遍历所有链表时都有效，只读取 Windows 返回的 IPv4 记录。
        unsafe {
            let ret = GetAdaptersAddresses(AF_INET as u32, flags, null(), it, &mut needed);
            if ret == ERROR_BUFFER_OVERFLOW {
                continue;
            }
            if ret != 0 {
                break;
            }
            while !it.is_null() {
                let a = &*it;
                if a.OperStatus == IfOperStatusUp {
                    let mut ptr = a.FirstUnicastAddress;
                    while !ptr.is_null() {
                        let addr = &(*ptr).Address;
                        if !addr.lpSockaddr.is_null()
                            && addr.iSockaddrLength >= size_of::<SOCKADDR_IN>() as i32
                            && (*addr.lpSockaddr).sa_family == AF_INET
                        {
                            let raw = (*addr.lpSockaddr.cast::<SOCKADDR_IN>())
                                .sin_addr
                                .S_un
                                .S_addr;
                            let ip = Ipv4Addr::from(raw.to_ne_bytes());
                            if ip.is_private() && !list.contains(&ip) {
                                list.push(ip)
                            }
                        }
                        ptr = (*ptr).Next;
                    }
                }
                it = a.Next;
            }
        }
        break;
    }
    list
}

pub fn valid_peer(ip: Ipv4Addr, local: &[Ipv4Addr]) -> bool {
    ip.is_private() && !local.contains(&ip)
}
pub struct Advert(UdpSocket);
impl Advert {
    pub fn new(ip: Ipv4Addr) -> io::Result<Self> {
        if !ip.is_private() {
            return Err(io::Error::other("仅允许局域网地址"));
        }
        let s = Socket::new(Domain::IPV4, Type::DGRAM, Some(Protocol::UDP))?;
        s.bind(&SocketAddrV4::new(ip, 0).into())?;
        s.set_multicast_if_v4(&ip)?;
        s.set_multicast_ttl_v4(1)?;
        s.set_multicast_loop_v4(false)?;
        s.set_nonblocking(true)?;
        Ok(Self(s.into()))
    }
    pub fn announce(&self) -> io::Result<usize> {
        self.0.send_to(BEACON, (GROUP, PORT))
    }
}

#[derive(Default)]
struct Candidates(BTreeMap<Ipv4Addr, Instant>);
impl Candidates {
    fn update(&mut self, local: &[Ipv4Addr], packet: Option<(Ipv4Addr, &[u8])>, now: Instant) {
        self.0.retain(|_, until| *until > now);
        if let Some((ip, data)) = packet
            && data == BEACON
            && valid_peer(ip, local)
            && (self.0.len() < 32 || self.0.contains_key(&ip))
        {
            self.0.insert(ip, now + Duration::from_secs(7));
        }
    }
}
pub struct Listener {
    stop: Arc<AtomicBool>,
    pub updates: mpsc::Receiver<Result<Vec<Ipv4Addr>, ()>>,
}
impl Drop for Listener {
    fn drop(&mut self) {
        self.stop.store(true, Ordering::Release);
    }
}
impl Listener {
    pub fn start(local: Vec<Ipv4Addr>) -> Self {
        let stop = Arc::new(AtomicBool::new(false));
        let done = stop.clone();
        let (tx, updates) = mpsc::sync_channel(3);
        thread::spawn(move || {
            let listen = || -> io::Result<()> {
                // 上一个收听线程的读超时最多 300 ms。刷新时给旧套接字一次释放的机会。
                let address = (Ipv4Addr::UNSPECIFIED, PORT);
                let sock = match UdpSocket::bind(address) {
                    Err(e) if e.kind() == io::ErrorKind::AddrInUse => {
                        thread::sleep(Duration::from_millis(350));
                        if done.load(Ordering::Acquire) {
                            return Ok(());
                        }
                        UdpSocket::bind(address)?
                    }
                    other => other?,
                };
                let mut joined = false;
                for ip in &local {
                    joined |= sock.join_multicast_v4(&GROUP, ip).is_ok();
                }
                if !joined {
                    return Err(io::Error::other("无法收听配对公告"));
                }
                sock.set_read_timeout(Some(Duration::from_millis(300)))?;
                let mut buf = vec![0; 65535];
                let mut seen = Candidates::default();
                let mut last = Vec::new();
                while !done.load(Ordering::Acquire) {
                    let msg = match sock.recv_from(&mut buf) {
                        Ok((n, SocketAddr::V4(addr))) => Some((*addr.ip(), &buf[..n])),
                        Ok(_) => None,
                        Err(e)
                            if matches!(
                                e.kind(),
                                io::ErrorKind::TimedOut | io::ErrorKind::WouldBlock
                            ) =>
                        {
                            None
                        }
                        Err(e) => return Err(e),
                    };
                    seen.update(&local, msg, Instant::now());
                    let current: Vec<_> = seen.0.keys().copied().collect();
                    if current != last && tx.try_send(Ok(current.clone())).is_ok() {
                        last = current
                    }
                }
                Ok(())
            };
            if listen().is_err() {
                let _ = tx.try_send(Err(()));
            }
        });
        Self { stop, updates }
    }
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn addresses() {
        let own = Ipv4Addr::new(192, 168, 1, 4);
        assert!(!valid_peer(own, &[own]));
        for addr in [
            "127.0.0.1",
            "169.254.0.1",
            "8.8.8.8",
            "172.32.1.1",
            "224.0.0.1",
        ] {
            assert!(!valid_peer(addr.parse().unwrap(), &[own]));
        }
        for addr in ["10.1.2.3", "172.16.1.1", "172.31.255.2", "192.168.1.2"] {
            assert!(valid_peer(addr.parse().unwrap(), &[own]));
        }
        assert!(interfaces().iter().all(|ip| ip.is_private()));
    }
    #[test]
    fn ephemeral_candidates() {
        let mut scan = Candidates::default();
        let now = Instant::now();
        let addr = Ipv4Addr::new(10, 20, 1, 1);
        scan.update(&[], Some((addr, b"RemoteMCP/1 waiting")), now);
        scan.update(&[addr], Some((addr, BEACON)), now);
        assert!(scan.0.is_empty());
        for i in 1..50 {
            scan.update(&[], Some((Ipv4Addr::new(10, 2, 3, i), BEACON)), now);
        }
        assert_eq!(scan.0.len(), 32);
        scan.update(&[], None, now + Duration::from_secs(7));
        assert!(scan.0.is_empty());
    }
}
