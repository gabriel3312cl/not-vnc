//! Conexion, reconexion, recepcion de video y envio fiable de input.
use crate::{blob, proto::{self, Hello, Keys}, reassembly::{Frame, Reassembler}};
use std::collections::VecDeque;
use std::net::{SocketAddr, ToSocketAddrs, UdpSocket};
use std::sync::{atomic::{AtomicBool, Ordering::Relaxed}, mpsc::Sender, Arc, Mutex, OnceLock};
use std::time::{Duration, Instant};

pub fn now_us() -> u64 {
    static T0: OnceLock<Instant> = OnceLock::new();
    // Empieza en 10 s para que las restas de tiempos nunca queden en cero
    T0.get_or_init(Instant::now).elapsed().as_micros() as u64 + 10_000_000
}

#[derive(Clone, Copy)]
pub struct Event { pub kind: u8, pub a: u8, pub x: u16, pub y: u16 }
pub const MOVE: u8 = 0;
pub const BUTTON: u8 = 1;
pub const SCROLL: u8 = 2;
pub const KEY: u8 = 3;
pub const RELEASE_ALL: u8 = 4;

#[derive(Default, Clone)]
pub struct Stats {
    pub connected: bool,
    pub peer: String,
    pub mbps_target: u16,
    pub width: u16,
    pub height: u16,
    pub rtt_us: u64,
    /// reloj del host - reloj local
    pub offset_us: i64,
    pub frames: u64,
    pub bytes: u64,
    pub nacks: u64,
    pub keyframe_requests: u64,
    pub encode_us: u64,
    /// captura -> frame completo en el cliente
    pub arrive_us: u64,
    /// captura -> Present
    pub total_us: u64,
    pub decode_us: u64,
    pub shown: u64,
    pub error: String,
}

struct Link {
    peer: SocketAddr, keys: Arc<Keys>, counter: u64,
    queue: VecDeque<Event>, first_seq: u32, last_input_tx: u64,
    held_move: Option<Event>, last_move: u64, clip: blob::Sender,
}

pub struct Shared {
    sock: UdpSocket,
    link: Mutex<Option<Link>>,
    pub stats: Mutex<Stats>,
    pub quit: AtomicBool,
    pub need_key: AtomicBool,
    /// Bloques recibidos: (clase, contenido)
    blobs: Mutex<Option<Box<dyn Fn(u8, Vec<u8>) + Send>>>,
}

impl Shared {
    pub fn new() -> std::io::Result<Arc<Self>> {
        let sock = UdpSocket::bind("0.0.0.0:0")?;
        big_buffer(&sock);
        Ok(Arc::new(Shared { sock, link: Mutex::new(None), stats: Mutex::default(),
            quit: AtomicBool::new(false), need_key: AtomicBool::new(false), blobs: Mutex::new(None) }))
    }

    pub fn input(&self, e: Event) {
        let mut g = self.link.lock().unwrap();
        let Some(l) = g.as_mut() else { return };
        let now = now_us();
        if e.kind == MOVE && now - l.last_move < 4_000 { l.held_move = Some(e); return; }
        if let Some(m) = l.held_move.take() { if e.kind != MOVE { l.queue.push_back(m); } }
        if e.kind == MOVE { l.last_move = now; }
        l.queue.push_back(e);
        self.flush(l, now);
    }

    fn flush(&self, l: &mut Link, now: u64) {
        if l.queue.is_empty() { return; }
        let n = l.queue.len().min(100);
        let mut p = vec![1];
        p.extend(l.first_seq.to_le_bytes());
        p.push(n as u8);
        for e in l.queue.iter().take(n) {
            p.extend([e.kind, e.a]);
            p.extend(e.x.to_le_bytes());
            p.extend(e.y.to_le_bytes());
            p.extend([0, 0]);
        }
        l.last_input_tx = now;
        self.send(l, &p);
    }

    fn send(&self, l: &mut Link, plain: &[u8]) {
        l.counter += 1;
        let _ = self.sock.send_to(&proto::seal(&l.keys.tx, l.counter, plain), l.peer);
    }

    fn send_msg(&self, plain: &[u8]) {
        if let Some(l) = self.link.lock().unwrap().as_mut() { self.send(l, plain); }
    }

    pub fn on_blob(&self, f: impl Fn(u8, Vec<u8>) + Send + 'static) { *self.blobs.lock().unwrap() = Some(Box::new(f)); }

    /// Devuelve false si no hay conexion.
    pub fn send_clipboard(&self, text: String) -> bool {
        let mut g = self.link.lock().unwrap();
        let Some(l) = g.as_mut() else { return false };
        l.clip.set(text.into_bytes(), now_us());
        self.flush_blobs(l);
        true
    }

    fn flush_blobs(&self, l: &mut Link) {
        for m in l.clip.due(blob::CLIPBOARD, now_us()) { self.send(l, &[&[7], m.as_slice()].concat()); }
    }

    pub fn close(&self) {
        self.quit.store(true, Relaxed);
        for _ in 0..3 { self.send_msg(&[5]); }
    }
}

#[cfg(unix)]
fn big_buffer(_: &UdpSocket) {}
#[cfg(windows)]
fn big_buffer(s: &UdpSocket) {
    use std::os::windows::io::AsRawSocket;
    #[link(name = "ws2_32")]
    extern "system" { fn setsockopt(s: usize, level: i32, opt: i32, val: *const u8, len: i32) -> i32; }
    let v: i32 = 8 << 20;
    unsafe { setsockopt(s.as_raw_socket() as usize, 0xffff, 0x1002, &v as *const i32 as *const u8, 4); }
}

fn connect(sh: &Shared, hosts: &[String], psk: &[u8; 32]) -> Option<(SocketAddr, Keys, u64)> {
    let hello = Hello::new(psk);
    let mut sent: Vec<(SocketAddr, u64)> = vec![];
    let start = now_us();
    let mut last = 0;
    let mut buf = [0u8; 2048];
    sh.sock.set_read_timeout(Some(Duration::from_millis(50))).ok()?;
    // La primera direccion (LAN) tiene 200 ms de ventaja sobre las demas
    while now_us() - start < 3_000_000 && !sh.quit.load(Relaxed) {
        if now_us() - last > 200_000 {
            last = now_us();
            let n = if last - start < 150_000 { 1 } else { hosts.len() };
            for h in &hosts[..n] {
                let full = if h.contains(':') { h.clone() } else { format!("{h}:{}", proto::PORT) };
                let Some(a) = full.to_socket_addrs().ok().and_then(|mut i| i.find(SocketAddr::is_ipv4)) else {
                    sh.stats.lock().unwrap().error = format!("no se pudo resolver {h}");
                    continue;
                };
                let _ = sh.sock.send_to(&hello.packet, a);
                sent.retain(|(x, _)| *x != a);
                sent.push((a, now_us()));
            }
        }
        if let Ok((n, from)) = sh.sock.recv_from(&mut buf) {
            let Some((_, t)) = sent.iter().find(|(a, _)| *a == from) else { continue };
            if hello.verify(psk, &buf[..n]) {
                let rtt = now_us() - t;
                return Some((from, hello.finish(psk, &buf[..n]), rtt));
            }
        }
    }
    None
}

/// Bucle de red. `mbps` = 0 elige segun la latencia medida.
pub fn run(sh: Arc<Shared>, hosts: Vec<String>, psk: [u8; 32], mbps: u16, out: Sender<Frame>) {
    while !sh.quit.load(Relaxed) {
        let Some((peer, keys, rtt)) = connect(&sh, &hosts, &psk) else {
            let mut s = sh.stats.lock().unwrap();
            if s.error.is_empty() { s.error = "sin respuesta: revisa IP, clave y firewall".into(); }
            continue;
        };
        let rate = match mbps { 0 if rtt < 12_000 => 150, 0 => 30, m => m };
        let keys = Arc::new(keys);
        *sh.link.lock().unwrap() = Some(Link { peer, keys: keys.clone(), counter: 0, queue: VecDeque::new(),
            first_seq: 0, last_input_tx: 0, held_move: None, last_move: 0, clip: blob::Sender::default() });
        {
            let mut s = sh.stats.lock().unwrap();
            *s = Stats { connected: true, peer: peer.to_string(), mbps_target: rate, rtt_us: rtt, ..Stats::default() };
        }
        session(&sh, peer, &keys, rate, &out);
        *sh.link.lock().unwrap() = None;
        sh.stats.lock().unwrap().connected = false;
    }
}

fn session(sh: &Arc<Shared>, peer: SocketAddr, keys: &Keys, rate: u16, out: &Sender<Frame>) {
    let asm = Mutex::new(Reassembler::default());
    let last_rx = Mutex::new(now_us());
    let alive = AtomicBool::new(true);
    let _ = sh.sock.set_read_timeout(Some(Duration::from_millis(500)));
    std::thread::scope(|sc| {
        sc.spawn(|| {
            let (mut ping, mut start, mut key) = (0, 0, now_us());
            while alive.load(Relaxed) {
                let now = now_us();
                if sh.quit.load(Relaxed) || now.saturating_sub(*last_rx.lock().unwrap()) > 3_000_000 {
                    alive.store(false, Relaxed);
                    break;
                }
                let rtt = sh.stats.lock().unwrap().rtt_us;
                let (waiting, nacks, stalled) = {
                    let mut a = asm.lock().unwrap();
                    (a.waiting_first(), a.nacks(now, rtt), a.stalled(now, rtt))
                };
                if waiting && now - start > 250_000 {
                    start = now;
                    sh.send_msg(&[&[6], rate.to_le_bytes().as_slice()].concat());
                }
                if now - ping > 100_000 {
                    ping = now;
                    sh.send_msg(&[&[2], now.to_le_bytes().as_slice()].concat());
                }
                if !nacks.is_empty() { sh.stats.lock().unwrap().nacks += nacks.len() as u64; }
                for (id, idx) in nacks {
                    let mut m = vec![3];
                    m.extend(id.to_le_bytes());
                    m.extend((idx.len() as u16).to_le_bytes());
                    idx.iter().for_each(|i| m.extend(i.to_le_bytes()));
                    sh.send_msg(&m);
                }
                if (stalled || sh.need_key.load(Relaxed) || (waiting && now - key > 1_000_000)) && now - key > 250_000 {
                    key = now;
                    sh.need_key.store(false, Relaxed);
                    sh.stats.lock().unwrap().keyframe_requests += 1;
                    sh.send_msg(&[4]);
                }
                if let Some(l) = sh.link.lock().unwrap().as_mut() {
                    sh.flush_blobs(l);
                    if l.held_move.is_some() && now.saturating_sub(l.last_move) >= 4_000 {
                        let m = l.held_move.take().unwrap();
                        l.last_move = now;
                        l.queue.push_back(m);
                        sh.flush(l, now);
                    } else if now.saturating_sub(l.last_input_tx) > rtt + 20_000 {
                        sh.flush(l, now);
                    }
                }
                std::thread::sleep(Duration::from_millis(3));
            }
        });
        let mut buf = [0u8; 2048];
        let mut best_rtt = u64::MAX;
        let mut inbox = [blob::Receiver::default(), blob::Receiver::default()];
        while alive.load(Relaxed) {
            // En Windows un ICMP de puerto cerrado llega aqui como error: se ignora
            let Ok((n, from)) = sh.sock.recv_from(&mut buf) else { continue };
            if from != peer { continue; }
            let Some(p) = proto::open(&keys.rx, &buf[..n]) else { continue };
            let now = now_us();
            *last_rx.lock().unwrap() = now;
            match p[0] {
                1 => {
                    let mut a = asm.lock().unwrap();
                    a.push(&p[1..], now);
                    while let Some(f) = a.pop() {
                        let mut s = sh.stats.lock().unwrap();
                        s.frames += 1;
                        s.bytes += f.data.len() as u64;
                        s.encode_us = f.encode_us as u64;
                        s.arrive_us = (now as i64 + s.offset_us - f.capture_us as i64).max(0) as u64;
                        drop(s);
                        if out.send(f).is_err() { alive.store(false, Relaxed); }
                    }
                }
                2 if p.len() >= 29 => {
                    let u64at = |i: usize| u64::from_le_bytes(p[i..i + 8].try_into().unwrap());
                    let u32at = |i: usize| u32::from_le_bytes(p[i..i + 4].try_into().unwrap());
                    let (sent, host, ack, last) = (u64at(1), u64at(9), u32at(17), u32at(21));
                    if let Some(l) = sh.link.lock().unwrap().as_mut() {
                        while ack.wrapping_sub(l.first_seq) as i32 > 0 && l.queue.pop_front().is_some() { l.first_seq += 1; }
                    }
                    asm.lock().unwrap().announce(last);
                    let mut s = sh.stats.lock().unwrap();
                    (s.width, s.height) = (u16::from_le_bytes([p[25], p[26]]), u16::from_le_bytes([p[27], p[28]]));
                    if sent != 0 && sent <= now {
                        let rtt = now - sent;
                        s.rtt_us = (s.rtt_us * 7 + rtt) / 8;
                        best_rtt = best_rtt.saturating_add(best_rtt / 100);
                        if rtt <= best_rtt { best_rtt = rtt; s.offset_us = host as i64 - (sent + rtt / 2) as i64; }
                    }
                }
                3 if p.len() > 1 && (p[1] as usize) < inbox.len() => {
                    let Some(((id, i), done)) = inbox[p[1] as usize].push(&p[2..]) else { continue };
                    let mut a = vec![8, p[1]];
                    a.extend(id.to_le_bytes());
                    a.extend(i.to_le_bytes());
                    sh.send_msg(&a);
                    if let (Some(d), Some(f)) = (done, sh.blobs.lock().unwrap().as_ref()) { f(p[1], d); }
                }
                4 if p.len() >= 8 && p[1] == blob::CLIPBOARD => {
                    if let Some(l) = sh.link.lock().unwrap().as_mut() {
                        l.clip.ack(u32::from_le_bytes(p[2..6].try_into().unwrap()), u16::from_le_bytes([p[6], p[7]]) as usize);
                    }
                }
                _ => {}
            }
        }
    });
}
