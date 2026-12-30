//! 仅本次邀请的证书和 TLS 1.3。证书不写盘。身份来自两端人工比对本次 TLS 通道指纹。
//! 客户端把本次临时证书加入独立的根集合，仍由 rustls 执行签名、有效期与主机名核验。
use crate::common::{random_u64, read_bytes, write_bytes};
use rustls::{
    ClientConfig, ClientConnection, RootCertStore, ServerConfig, ServerConnection, StreamOwned,
    pki_types::{CertificateDer, PrivatePkcs8KeyDer, ServerName},
};
use std::{
    io,
    net::TcpStream,
    sync::Arc,
    time::{Duration, Instant},
};
const SUBJECT: &str = "pair.lan-mcp.invalid";
const LABEL: &[u8] = b"EXPORTER-LanMcp-v2-pair";
const CERT_LIMIT: usize = 4096;
// 单文件构建使用 ring 的标准 TLS 1.3 提供程序。该后端仅提供经典密钥交换。
#[allow(deprecated, reason = "此构建保留 ring，随 rustls 后端支持情况升级")]
fn provider() -> Arc<rustls::crypto::CryptoProvider> {
    Arc::new(rustls::crypto::ring::default_provider())
}
pub const PIN_LIFETIME: Duration = Duration::from_secs(120);
pub const DECISION: Duration = Duration::from_secs(45);

pub type HostStream = StreamOwned<ServerConnection, TcpStream>;
pub type GuestStream = StreamOwned<ClientConnection, TcpStream>;

pub struct Ticket {
    pub code: String,
    pub expires: Instant,
    left: u8,
}
impl Ticket {
    pub fn new() -> io::Result<Self> {
        let number = loop {
            let n = random_u64()?;
            if n < u64::MAX - (u64::MAX % 10000) {
                break n % 10000;
            }
        };
        Ok(Self {
            code: format!("{number:04}"),
            expires: Instant::now() + PIN_LIFETIME,
            left: 5,
        })
    }
    pub fn open(&self) -> bool {
        self.left != 0 && Instant::now() < self.expires
    }
    pub fn consume(&mut self, input: &str) -> bool {
        if !self.open() {
            return false;
        }
        self.left -= 1;
        if input == self.code {
            self.left = 0;
            return true;
        }
        false
    }
}
pub fn valid_pin(value: &str) -> bool {
    value.len() == 4 && value.bytes().all(|b| b.is_ascii_digit())
}

fn mark(bytes: [u8; 10]) -> String {
    bytes
        .as_chunks::<2>()
        .0
        .iter()
        .map(|b| format!("{:02X}{:02X}", b[0], b[1]))
        .collect::<Vec<_>>()
        .join("  ")
}
fn setup(tcp: &TcpStream) -> io::Result<()> {
    tcp.set_nonblocking(false)?;
    tcp.set_read_timeout(Some(Duration::from_secs(6)))?;
    tcp.set_write_timeout(Some(Duration::from_secs(6)))?;
    tcp.set_nodelay(true)
}
pub struct Invitation {
    cert: CertificateDer<'static>,
    cfg: Arc<ServerConfig>,
}
impl Invitation {
    pub fn create() -> io::Result<Self> {
        let rcgen::CertifiedKey { cert, signing_key } =
            rcgen::generate_simple_self_signed(vec![SUBJECT.to_string()])
                .map_err(io::Error::other)?;
        let cert = cert.der().clone();
        let key = PrivatePkcs8KeyDer::from(signing_key.serialize_der());
        let mut cfg = ServerConfig::builder_with_provider(provider())
            .with_protocol_versions(&[&rustls::version::TLS13])
            .map_err(io::Error::other)?
            .with_no_client_auth()
            .with_single_cert(vec![cert.clone()], key.into())
            .map_err(io::Error::other)?;
        cfg.send_tls13_tickets = 0;
        Ok(Self {
            cert,
            cfg: Arc::new(cfg),
        })
    }
    pub fn accept(&self, mut tcp: TcpStream) -> io::Result<(HostStream, String)> {
        setup(&tcp)?;
        write_bytes(&mut tcp, self.cert.as_ref(), CERT_LIMIT)?;
        let mut tls = ServerConnection::new(self.cfg.clone()).map_err(io::Error::other)?;
        while tls.is_handshaking() {
            tls.complete_io(&mut tcp)?;
        }
        let id = mark(
            tls.export_keying_material([0; 10], LABEL, None)
                .map_err(io::Error::other)?,
        );
        Ok((StreamOwned::new(tls, tcp), id))
    }
}
pub fn connect(mut tcp: TcpStream) -> io::Result<(GuestStream, String)> {
    setup(&tcp)?;
    let cert = CertificateDer::from(read_bytes(&mut tcp, CERT_LIMIT)?);
    let mut roots = RootCertStore::empty();
    roots.add(cert.clone()).map_err(io::Error::other)?;
    let cfg = ClientConfig::builder_with_provider(provider())
        .with_protocol_versions(&[&rustls::version::TLS13])
        .map_err(io::Error::other)?
        .with_root_certificates(roots)
        .with_no_client_auth();
    let name = ServerName::try_from(SUBJECT).map_err(io::Error::other)?;
    let mut tls = ClientConnection::new(Arc::new(cfg), name).map_err(io::Error::other)?;
    while tls.is_handshaking() {
        tls.complete_io(&mut tcp)?;
    }
    if tls.peer_certificates().and_then(|chain| chain.first()) != Some(&cert) {
        return Err(io::Error::other("服务器证书发生变化。"));
    }
    let id = mark(
        tls.export_keying_material([0; 10], LABEL, None)
            .map_err(io::Error::other)?,
    );
    Ok((StreamOwned::new(tls, tcp), id))
}
#[cfg(test)]
mod tests {
    use super::*;
    use std::{
        net::{Ipv4Addr, TcpListener},
        thread,
    };
    #[test]
    fn pin_once() {
        let mut t = Ticket::new().unwrap();
        let code = t.code.clone();
        assert!(valid_pin(&code));
        assert!(valid_pin("0000"));
        assert!(!valid_pin("００００"));
        assert!(!valid_pin("123"));
        assert!(t.consume(&code));
        assert!(!t.consume(&code));
        let mut t = Ticket::new().unwrap();
        for _ in 0..5 {
            assert!(!t.consume("bad"));
        }
        assert!(!t.open());
        let mut t = Ticket::new().unwrap();
        t.expires = Instant::now();
        assert!(!t.consume(&t.code.clone()));
    }
    #[test]
    fn matching_tls_channel() {
        let addr = TcpListener::bind((Ipv4Addr::LOCALHOST, 0)).unwrap();
        let ip = addr.local_addr().unwrap();
        let host = thread::spawn(move || {
            let invite = Invitation::create().unwrap();
            let (tcp, _) = addr.accept().unwrap();
            let (mut h, mark) = invite.accept(tcp).unwrap();
            write_bytes(&mut h, b"test", 100).unwrap();
            mark
        });
        let (mut g, id) = connect(TcpStream::connect(ip).unwrap()).unwrap();
        assert_eq!(read_bytes(&mut g, 100).unwrap(), b"test");
        assert_eq!(host.join().unwrap(), id);
    }
}
