//! virtio-net with user-mode NAT ("slirp"): the guest's network is a private 10.0.2.0/24 that
//! this VMM answers, and its TCP connections and DNS queries leave through Iskra's own sockets.
//! No host NIC, bridge or privileges are needed, like QEMU's `-netdev user` or bhyve's slirp
//! back end.
//!
//! Guest view: address 10.0.2.15/24, gateway 10.0.2.2, DNS 10.0.2.3 (set statically by the
//! guest's init). A smoltcp interface owns .2 and .3 and accepts packets for any address
//! (AnyIP): each guest SYN gets a listening socket for its destination, and the accepted
//! connection is joined to a `TcpStream` to the real destination, opened on a thread. DNS
//! queries to .3 are forwarded to Iskra's resolver (/etc/net/dns). Other UDP (QUIC) and ICMP
//! are dropped, so browsers fall back to TCP.
//!
//! **Ports between VMs** (`Ports`): a connection to the gateway on a given port goes to a Unix
//! socket, and connections to such a socket go to a port of the guest. Two VMMs sharing a socket
//! give one VM exactly one port of the other, with nothing open on Iskra's own network.

use std::{
    collections::{HashMap, VecDeque},
    io::{ErrorKind, Read, Write},
    net::{Ipv4Addr, Shutdown, SocketAddr, SocketAddrV4, TcpStream, UdpSocket},
    os::unix::{
        fs::PermissionsExt,
        net::{UnixListener, UnixStream},
    },
    path::PathBuf,
    sync::{
        atomic::{AtomicBool, Ordering},
        mpsc::{self, Receiver, Sender, TryRecvError},
        Arc, Mutex,
    },
    thread,
    time::Duration,
};

use smoltcp::{
    iface::{Config, Interface, SocketHandle, SocketSet},
    phy::{self, Device, DeviceCapabilities, Medium},
    socket::{tcp, udp},
    time::Instant as SmolInstant,
    wire::{
        EthernetAddress, EthernetFrame, EthernetProtocol, HardwareAddress, IpAddress, IpCidr, IpEndpoint,
        IpListenEndpoint, IpProtocol, Ipv4Address, Ipv4Packet, TcpPacket,
    },
};

use crate::{
    virtio::{Backend, Queue},
    Vm,
};

/// `ISKRA_NET_DEBUG=1`: log each connection's life on stderr.
fn debug() -> bool {
    static ON: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
    *ON.get_or_init(|| std::env::var_os("ISKRA_NET_DEBUG").is_some())
}

macro_rules! dlog {
    ($($a:tt)*) => { if debug() { eprintln!("[net] {}", format!($($a)*)); } };
}

/// The guest's MAC address (locally administered).
pub const GUEST_MAC: [u8; 6] = [0x52, 0x54, 0x00, 0x12, 0x34, 0x56];
const GATEWAY_MAC: [u8; 6] = [0x52, 0x55, 0x0A, 0x00, 0x02, 0x02];
const GATEWAY: Ipv4Address = Ipv4Address::new(10, 0, 2, 2);
const DNS: Ipv4Address = Ipv4Address::new(10, 0, 2, 3);
const GUEST: Ipv4Address = Ipv4Address::new(10, 0, 2, 15);
/// How long the guest may take to answer a connection made to it.
const GUEST_ANSWER: Duration = Duration::from_secs(10);
/// Connections that may wait for the guest's network to come up.
const MAX_WAITING: usize = 32;
/// Legacy virtio-net header without mergeable buffers.
const HDR_LEN: usize = 10;
const VIRTIO_NET_F_MAC: u32 = 1 << 5;
const MAX_FLOWS: usize = 512;
const TCP_BUF: usize = 256 * 1024;

/// Ports shared with other VMs. Outlives `Net`, which is made anew when the guest resets its
/// network device.
#[derive(Clone, Default)]
pub struct Ports {
    /// The gateway's port -> the Unix socket it leads to.
    connect: Vec<(u16, PathBuf)>,
    /// The guest's port, and the connections for it that were accepted.
    listen: Option<(u16, Arc<Mutex<VecDeque<UnixStream>>>)>,
}

impl Ports {
    pub fn connect(&mut self, port: u16, socket: &str) {
        self.connect.push((port, socket.into()));
    }

    /// Accepts connections on `socket`, which only root can use, for the guest's `port`.
    pub fn listen(&mut self, port: u16, socket: &str) -> std::io::Result<()> {
        let _ = std::fs::remove_file(socket);
        let listener = UnixListener::bind(socket)?;
        std::fs::set_permissions(socket, std::fs::Permissions::from_mode(0o600))?;
        let queue = Arc::new(Mutex::new(VecDeque::new()));
        self.listen = Some((port, queue.clone()));
        thread::Builder::new().name("port".into()).spawn(move || {
            for conn in listener.incoming() {
                let Ok(conn) = conn else {
                    thread::sleep(Duration::from_millis(100));
                    continue;
                };
                let mut queue = queue.lock().unwrap();
                if queue.len() < MAX_WAITING {
                    queue.push_back(conn); // else it is closed
                }
            }
        })?;
        Ok(())
    }
}

/// The other end of a guest's connection, before it is open.
enum Target {
    Tcp(SocketAddr),
    Socket(PathBuf),
    Accepted(UnixStream),
}

enum Conn {
    Tcp(TcpStream),
    Unix(UnixStream),
}

impl Conn {
    fn open(target: Target) -> std::io::Result<Conn> {
        let unix = |s: UnixStream| {
            // Never blocks, so that its threads notice when the connection ends.
            s.set_nonblocking(true)?;
            Ok(Conn::Unix(s))
        };
        match target {
            Target::Tcp(addr) => TcpStream::connect_timeout(&addr, Duration::from_secs(15)).map(Conn::Tcp),
            Target::Socket(path) => unix(UnixStream::connect(path)?),
            Target::Accepted(s) => unix(s),
        }
    }
    fn try_clone(&self) -> std::io::Result<Conn> {
        match self {
            Conn::Tcp(s) => s.try_clone().map(Conn::Tcp),
            Conn::Unix(s) => s.try_clone().map(Conn::Unix),
        }
    }
    fn shutdown(&self, how: Shutdown) -> std::io::Result<()> {
        match self {
            Conn::Tcp(s) => s.shutdown(how),
            Conn::Unix(s) => s.shutdown(how),
        }
    }
}

impl Read for Conn {
    fn read(&mut self, buf: &mut [u8]) -> std::io::Result<usize> {
        match self {
            Conn::Tcp(s) => s.read(buf),
            Conn::Unix(s) => s.read(buf),
        }
    }
}

impl Write for Conn {
    fn write(&mut self, buf: &[u8]) -> std::io::Result<usize> {
        match self {
            Conn::Tcp(s) => s.write(buf),
            Conn::Unix(s) => s.write(buf),
        }
    }
    fn flush(&mut self) -> std::io::Result<()> {
        Ok(())
    }
}

/// Frames between the guest and smoltcp.
#[derive(Default)]
struct Wire {
    to_stack: VecDeque<Vec<u8>>,
    to_guest: VecDeque<Vec<u8>>,
}

struct RxTok(Vec<u8>);
struct TxTok<'a>(&'a mut VecDeque<Vec<u8>>);

impl phy::RxToken for RxTok {
    fn consume<R, F: FnOnce(&[u8]) -> R>(self, f: F) -> R {
        f(&self.0)
    }
}
impl phy::TxToken for TxTok<'_> {
    fn consume<R, F: FnOnce(&mut [u8]) -> R>(self, len: usize, f: F) -> R {
        let mut buf = vec![0u8; len];
        let r = f(&mut buf);
        self.0.push_back(buf);
        r
    }
}
impl Device for Wire {
    type RxToken<'a> = RxTok;
    type TxToken<'a> = TxTok<'a>;
    fn receive(&mut self, _: SmolInstant) -> Option<(RxTok, TxTok<'_>)> {
        let f = self.to_stack.pop_front()?;
        Some((RxTok(f), TxTok(&mut self.to_guest)))
    }
    fn transmit(&mut self, _: SmolInstant) -> Option<TxTok<'_>> {
        Some(TxTok(&mut self.to_guest))
    }
    fn capabilities(&self) -> DeviceCapabilities {
        let mut c = DeviceCapabilities::default();
        c.medium = Medium::Ethernet;
        c.max_transmission_unit = 1514;
        c
    }
}

/// Events from the host-side threads.
enum Host {
    /// Connected; a handle to shut the connection down when the flow ends.
    Opened(u64, Conn),
    Failed(u64),
    Data(u64, Vec<u8>),
    Eof(u64),
    Dns(IpEndpoint, Vec<u8>),
}

struct Flow {
    handle: SocketHandle,
    /// Guest bytes for the writer thread (queued until the real connection is up); dropped when
    /// the guest closes its side, which shuts down the real connection's write side.
    to_host: Option<Sender<Vec<u8>>>,
    /// Tells the host threads to stop (the flow is gone).
    closed: Arc<AtomicBool>,
    /// The real connection, to shut it down (and wake its reader) when the flow ends.
    host: Option<Conn>,
    /// For a connection to the guest: when it must have answered.
    answer_by: Option<std::time::Instant>,
    /// Bytes from the destination not yet accepted by the guest's window.
    to_guest: VecDeque<u8>,
    host_eof: bool,
    guest_eof: bool,
    failed: bool,
}

pub struct Net {
    ports: Ports,
    wire: Wire,
    iface: Interface,
    sockets: SocketSet<'static>,
    dns: SocketHandle,
    flows: HashMap<u64, Flow>,
    /// (guest address, guest port, destination address, destination port) -> flow id
    keys: HashMap<(Ipv4Address, u16, Ipv4Address, u16), u64>,
    next_id: u64,
    events_tx: Sender<Host>,
    events: Receiver<Host>,
    upstream_dns: Ipv4Addr,
    start: std::time::Instant,
    buf: Vec<u8>,
}

impl Net {
    pub fn new(ports: Ports) -> Self {
        let mut wire = Wire::default();
        let start = std::time::Instant::now();
        let config = Config::new(HardwareAddress::Ethernet(EthernetAddress(GATEWAY_MAC)));
        let mut iface = Interface::new(config, &mut wire, SmolInstant::from_millis(0));
        iface.update_ip_addrs(|a| {
            let _ = a.push(IpCidr::new(IpAddress::Ipv4(GATEWAY), 24));
            let _ = a.push(IpCidr::new(IpAddress::Ipv4(DNS), 24));
        });
        iface.set_any_ip(true);
        let _ = iface.routes_mut().add_default_ipv4_route(GATEWAY);
        let mut sockets = SocketSet::new(Vec::new());
        let udp_buf = || udp::PacketBuffer::new(vec![udp::PacketMetadata::EMPTY; 64], vec![0u8; 64 * 1024]);
        let mut dns_sock = udp::Socket::new(udp_buf(), udp_buf());
        let _ = dns_sock.bind(IpEndpoint::new(IpAddress::Ipv4(DNS), 53));
        let dns = sockets.add(dns_sock);
        let (events_tx, events) = mpsc::channel();
        let upstream_dns = std::fs::read_to_string("/etc/net/dns")
            .ok()
            .and_then(|s| s.lines().next().and_then(|l| l.trim().parse().ok()))
            .unwrap_or(Ipv4Addr::new(9, 9, 9, 9));
        Net {
            ports,
            wire,
            iface,
            sockets,
            dns,
            flows: HashMap::new(),
            keys: HashMap::new(),
            next_id: 1,
            events_tx,
            events,
            upstream_dns,
            start,
            buf: vec![0u8; 64 * 1024],
        }
    }

    fn now(&self) -> SmolInstant {
        SmolInstant::from_millis(self.start.elapsed().as_millis() as i64)
    }

    /// A frame the guest sent.
    pub fn from_guest(&mut self, frame: Vec<u8>) {
        if let Some((key, syn)) = tcp_key(&frame) {
            if syn && !self.keys.contains_key(&key) && self.flows.len() < MAX_FLOWS {
                self.open_flow(key);
            }
        } else if is_foreign_udp(&frame) {
            return; // only DNS to 10.0.2.3 is served
        }
        self.wire.to_stack.push_back(frame);
    }

    /// A guest SYN to `dst`: listen for it, and connect to the real destination meanwhile.
    fn open_flow(&mut self, key: (Ipv4Address, u16, Ipv4Address, u16)) {
        let (_, _, dst, dport) = key;
        let mut sock = tcp::Socket::new(tcp::SocketBuffer::new(vec![0; TCP_BUF]), tcp::SocketBuffer::new(vec![0; TCP_BUF]));
        sock.set_nagle_enabled(false);
        if sock.listen(IpListenEndpoint { addr: Some(IpAddress::Ipv4(dst)), port: dport }).is_err() {
            return;
        }
        let addr = SocketAddr::V4(SocketAddrV4::new(Ipv4Addr::from(dst.octets()), dport));
        let shared = self.ports.connect.iter().find(|(port, _)| dst == GATEWAY && *port == dport);
        let target = shared.map_or(Target::Tcp(addr), |(_, path)| Target::Socket(path.clone()));
        dlog!("SYN from guest port {} to {addr}", key.1);
        let id = self.add_flow(sock, target, None);
        self.keys.insert(key, id);
    }

    /// Opens a connection to the guest for each one accepted on the shared socket.
    fn open_accepted(&mut self) {
        let Some((port, queue)) = self.ports.listen.clone() else { return };
        while self.flows.len() < MAX_FLOWS {
            let Some(conn) = queue.lock().unwrap().pop_front() else { return };
            let mut sock =
                tcp::Socket::new(tcp::SocketBuffer::new(vec![0; TCP_BUF]), tcp::SocketBuffer::new(vec![0; TCP_BUF]));
            sock.set_nagle_enabled(false);
            let from = (IpAddress::Ipv4(GATEWAY), 40_000 + (self.next_id % 20_000) as u16);
            if let Err(e) = sock.connect(self.iface.context(), (IpAddress::Ipv4(GUEST), port), from) {
                eprintln!("[iskra-vmm-linux] net: connecting to the guest's port {port}: {e}");
                continue;
            }
            self.add_flow(sock, Target::Accepted(conn), Some(std::time::Instant::now() + GUEST_ANSWER));
        }
    }

    fn add_flow(&mut self, sock: tcp::Socket<'static>, target: Target, answer_by: Option<std::time::Instant>) -> u64 {
        let handle = self.sockets.add(sock);
        let id = self.next_id;
        self.next_id += 1;
        let (to_host, from_guest) = mpsc::channel::<Vec<u8>>();
        let closed = Arc::new(AtomicBool::new(false));
        self.flows.insert(
            id,
            Flow {
                handle,
                to_host: Some(to_host),
                closed: closed.clone(),
                host: None,
                answer_by,
                to_guest: VecDeque::new(),
                host_eof: false,
                guest_eof: false,
                failed: false,
            },
        );
        let tx = self.events_tx.clone();
        thread::spawn(move || host_connection(id, target, tx, from_guest, closed));
        id
    }

    /// Move data between the guest's connections and the real ones; returns frames for the guest
    /// waiting in `pending_frames()`.
    pub fn poll(&mut self) {
        self.open_accepted();
        loop {
            match self.events.try_recv() {
                Ok(Host::Opened(id, s)) => match { dlog!("#{id} connected"); self.flows.get_mut(&id) } {
                    Some(f) => f.host = Some(s),
                    None => {
                        let _ = s.shutdown(Shutdown::Both);
                    }
                },
                Ok(Host::Failed(id)) => {
                    dlog!("#{id} failed");
                    if let Some(f) = self.flows.get_mut(&id) {
                        f.failed = true;
                    }
                }
                Ok(Host::Data(id, d)) => {
                    dlog!("#{id} {} bytes from host", d.len());
                    if let Some(f) = self.flows.get_mut(&id) {
                        f.to_guest.extend(d);
                    }
                }
                Ok(Host::Eof(id)) => {
                    dlog!("#{id} host EOF");
                    if let Some(f) = self.flows.get_mut(&id) {
                        f.host_eof = true;
                    }
                }
                Ok(Host::Dns(ep, reply)) => {
                    let s = self.sockets.get_mut::<udp::Socket>(self.dns);
                    let _ = s.send_slice(&reply, ep);
                }
                Err(TryRecvError::Empty | TryRecvError::Disconnected) => break,
            }
        }
        let now = self.now();
        self.iface.poll(now, &mut self.wire, &mut self.sockets);

        // DNS queries from the guest.
        let mut queries = Vec::new();
        {
            let s = self.sockets.get_mut::<udp::Socket>(self.dns);
            while let Ok((data, meta)) = s.recv() {
                queries.push((data.to_vec(), meta.endpoint));
            }
        }
        for (q, ep) in queries {
            let tx = self.events_tx.clone();
            let upstream = SocketAddr::V4(SocketAddrV4::new(self.upstream_dns, 53));
            thread::spawn(move || {
                let Ok(s) = UdpSocket::bind("0.0.0.0:0") else { return };
                let _ = s.set_read_timeout(Some(Duration::from_secs(4)));
                if s.send_to(&q, upstream).is_ok() {
                    let mut buf = vec![0u8; 4096];
                    if let Ok((n, _)) = s.recv_from(&mut buf) {
                        let _ = tx.send(Host::Dns(ep, buf[..n].to_vec()));
                    }
                }
            });
        }

        // TCP flows.
        let mut done = Vec::new();
        let buf = &mut self.buf;
        for (&id, f) in self.flows.iter_mut() {
            let s = self.sockets.get_mut::<tcp::Socket>(f.handle);
            let waiting = matches!(s.state(), tcp::State::SynSent);
            if f.failed || waiting && f.answer_by.is_some_and(|t| std::time::Instant::now() > t) {
                s.abort();
                done.push(id);
                continue;
            }
            // Guest -> destination: queued for the writer thread (which waits for the connection).
            if let Some(to_host) = f.to_host.as_ref() {
                while s.can_recv() {
                    match s.recv_slice(buf) {
                        Ok(0) | Err(_) => break,
                        Ok(n) => {
                            dlog!("#{id} {n} bytes from guest (state {})", s.state());
                            let _ = to_host.send(buf[..n].to_vec());
                        }
                    }
                }
                let opened = !matches!(s.state(), tcp::State::Listen | tcp::State::SynSent | tcp::State::SynReceived);
                if opened && !s.may_recv() && !f.guest_eof {
                    dlog!("#{id} guest EOF (state {})", s.state());
                    f.guest_eof = true;
                    f.to_host = None; // the writer drains what is queued, then shuts down writing
                }
            }
            // Destination -> guest, as the guest's window allows.
            while !f.to_guest.is_empty() && s.can_send() {
                let (a, _) = f.to_guest.as_slices();
                match s.send_slice(a) {
                    Ok(0) | Err(_) => break,
                    Ok(n) => {
                        f.to_guest.drain(..n);
                    }
                }
            }
            if f.host_eof && f.to_guest.is_empty() && s.may_send() {
                s.close();
            }
            if matches!(s.state(), tcp::State::Closed | tcp::State::TimeWait) {
                done.push(id);
            }
        }
        for id in done {
            dlog!("#{id} closed");
            if let Some(f) = self.flows.remove(&id) {
                f.closed.store(true, Ordering::Relaxed); // host threads exit and close the socket
                if let Some(h) = f.host {
                    let _ = h.shutdown(Shutdown::Both); // wakes the blocked reader
                }
                self.sockets.remove(f.handle);
                self.keys.retain(|_, v| *v != id);
            }
        }
        let now = self.now();
        self.iface.poll(now, &mut self.wire, &mut self.sockets);
    }

    pub fn next_frame(&mut self) -> Option<Vec<u8>> {
        self.wire.to_guest.pop_front()
    }
    pub fn requeue_frame(&mut self, f: Vec<u8>) {
        self.wire.to_guest.push_front(f);
    }
    pub fn has_frames(&self) -> bool {
        !self.wire.to_guest.is_empty()
    }
}

/// The real side of a guest connection: connect, then a writer (guest bytes from `from_guest`)
/// and this thread as the reader.
///
/// Redox's TCP (netstack `read_buf`) returns 0 bytes whenever smoltcp's `may_recv()` is false,
/// which includes SYN-SENT, and `connect` can return before the handshake has finished. So a
/// 0-byte read before any data arrived means "not connected yet" (retried for up to 20 s), not
/// end of stream. The socket stays non-blocking; WouldBlock is waited out on both sides.
fn host_connection(id: u64, target: Target, tx: Sender<Host>, from_guest: Receiver<Vec<u8>>, closed: Arc<AtomicBool>) {
    let name = match &target {
        Target::Tcp(addr) => addr.to_string(),
        Target::Socket(path) => path.display().to_string(),
        Target::Accepted(_) => "accepted connection".to_string(),
    };
    let tcp = matches!(target, Target::Tcp(_));
    let s = match Conn::open(target) {
        Ok(s) => s,
        Err(e) => {
            eprintln!("[iskra-vmm-linux] net: connect {name}: {e}");
            let _ = tx.send(Host::Failed(id));
            return;
        }
    };
    // Reads go through a duplicate (try_clone) and writes through the original: on Redox a read on
    // the original socket returned 0 bytes ("end of stream") at once, a read on a duplicate
    // blocks until data arrives.
    let (Ok(mut reader), Ok(handle)) = (s.try_clone(), s.try_clone()) else {
        let _ = tx.send(Host::Failed(id));
        return;
    };
    let mut writer = s;
    if tx.send(Host::Opened(id, handle)).is_err() {
        return;
    }
    let wtx = tx.clone();
    let wclosed = closed.clone();
    thread::spawn(move || {
        for data in from_guest {
            let mut rest = &data[..];
            while !rest.is_empty() {
                match writer.write(rest) {
                    Ok(0) => break,
                    Ok(n) => {
                        dlog!("#{id} wrote {n} bytes to host");
                        rest = &rest[n..];
                    }
                    Err(e) if matches!(e.kind(), ErrorKind::WouldBlock | ErrorKind::Interrupted | ErrorKind::TimedOut) => {
                        if wclosed.load(Ordering::Relaxed) {
                            return;
                        }
                        thread::sleep(Duration::from_millis(2));
                    }
                    Err(e) => {
                        dlog!("#{id} write error {e}");
                        let _ = wtx.send(Host::Failed(id));
                        return;
                    }
                }
            }
        }
        // The guest closed its side. If the other end cannot be told that alone, end it all soon.
        if writer.shutdown(Shutdown::Write).is_err() && !tcp {
            thread::sleep(Duration::from_secs(2));
            let _ = wtx.send(Host::Eof(id));
            wclosed.store(true, Ordering::Relaxed);
        }
    });
    let mut buf = vec![0u8; 64 * 1024];
    let started = std::time::Instant::now();
    let mut got_data = false;
    // Unix sockets never block here: look less often while nothing comes.
    let mut pause = 1;
    while !closed.load(Ordering::Relaxed) {
        match reader.read(&mut buf) {
            Ok(0) if tcp && !got_data && started.elapsed() < Duration::from_secs(20) => {
                thread::sleep(Duration::from_millis(5)); // still connecting
            }
            Ok(0) => {
                let _ = tx.send(Host::Eof(id));
                break;
            }
            Ok(n) => {
                got_data = true;
                pause = 1;
                if tx.send(Host::Data(id, buf[..n].to_vec())).is_err() {
                    break;
                }
            }
            Err(e) if matches!(e.kind(), ErrorKind::WouldBlock | ErrorKind::Interrupted | ErrorKind::TimedOut) => {
                if e.kind() == ErrorKind::WouldBlock {
                    thread::sleep(Duration::from_millis(if tcp { 2 } else { pause }));
                    pause = (pause * 2).min(16);
                }
            }
            Err(e) => {
                dlog!("#{id} read error {e}");
                let _ = tx.send(Host::Eof(id));
                break;
            }
        }
    }
    let _ = reader.shutdown(Shutdown::Both);
}

/// For a guest TCP segment: its 4-tuple, and whether it opens a connection (SYN without ACK).
fn tcp_key(frame: &[u8]) -> Option<((Ipv4Address, u16, Ipv4Address, u16), bool)> {
    let eth = EthernetFrame::new_checked(frame).ok()?;
    if eth.ethertype() != EthernetProtocol::Ipv4 {
        return None;
    }
    let ip = Ipv4Packet::new_checked(eth.payload()).ok()?;
    if ip.next_header() != IpProtocol::Tcp {
        return None;
    }
    let tcp = TcpPacket::new_checked(ip.payload()).ok()?;
    let key = (ip.src_addr(), tcp.src_port(), ip.dst_addr(), tcp.dst_port());
    Some((key, tcp.syn() && !tcp.ack()))
}

/// UDP that is not DNS to the gateway's resolver address.
fn is_foreign_udp(frame: &[u8]) -> bool {
    let Ok(eth) = EthernetFrame::new_checked(frame) else { return false };
    if eth.ethertype() != EthernetProtocol::Ipv4 {
        return false;
    }
    let Ok(ip) = Ipv4Packet::new_checked(eth.payload()) else { return false };
    ip.next_header() == IpProtocol::Udp && ip.dst_addr() != DNS
}

/// The virtio-net device: queue 0 receive, queue 1 transmit.
pub struct VirtioNet {
    pub net: Net,
    ports: Ports,
}

impl VirtioNet {
    pub fn new(ports: Ports) -> Self {
        VirtioNet { net: Net::new(ports.clone()), ports }
    }

    /// Give waiting frames to the guest's receive buffers.
    fn deliver(&mut self, vm: &Vm, queues: &mut [Queue]) -> bool {
        let mut any = false;
        while self.net.has_frames() {
            let Some(chain) = queues[0].pop(vm) else { break };
            let frame = self.net.next_frame().unwrap();
            let mut pkt = vec![0u8; HDR_LEN];
            pkt.extend_from_slice(&frame);
            if chain.writable_len() < pkt.len() {
                // Too small for this frame (should not happen with 1526-byte buffers): drop it.
                queues[0].push_used(vm, chain.head, 0);
                any = true;
                continue;
            }
            let n = chain.write_all(vm, &pkt);
            queues[0].push_used(vm, chain.head, n);
            any = true;
        }
        any
    }
}

impl Backend for VirtioNet {
    fn device_id(&self) -> u16 {
        1
    }
    fn features(&self) -> u32 {
        VIRTIO_NET_F_MAC
    }
    fn config(&self) -> Vec<u8> {
        GUEST_MAC.to_vec()
    }
    fn num_queues(&self) -> usize {
        2
    }
    fn notify(&mut self, vm: &Vm, q: usize, queues: &mut [Queue]) -> bool {
        let mut any = false;
        if q == 1 {
            while let Some(chain) = queues[1].pop(vm) {
                let pkt = chain.read_all(vm);
                if pkt.len() > HDR_LEN {
                    self.net.from_guest(pkt[HDR_LEN..].to_vec());
                }
                queues[1].push_used(vm, chain.head, 0);
                any = true;
            }
            self.net.poll();
        }
        any | self.deliver(vm, queues)
    }
    fn poll(&mut self, vm: &Vm, queues: &mut [Queue]) -> bool {
        self.net.poll();
        self.deliver(vm, queues)
    }
    fn reset(&mut self) {
        self.net = Net::new(self.ports.clone());
    }
}

