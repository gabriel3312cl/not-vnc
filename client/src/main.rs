mod blob;
#[cfg_attr(not(windows), allow(dead_code))]
mod cursor;
#[cfg_attr(not(windows), allow(dead_code))]
mod keymap;
mod net;
mod proto;
mod reassembly;
#[cfg_attr(not(windows), allow(dead_code))]
mod view;
#[cfg(windows)]
mod win;

use std::io::Write;
use std::path::PathBuf;
use std::sync::mpsc::{channel, RecvTimeoutError};
use std::time::Duration;

const USAGE: &str = "uso: not-vnc --host IP[:puerto] [--host IP_WAN] [--key-file RUTA] [--mbps N] [--windowed]
  --host        se puede repetir: la primera (LAN) tiene prioridad
  --key-file    por defecto key.txt junto al ejecutable
  --mbps        2-500; por defecto 150 en LAN y 30 en WAN
diagnostico: --headless [--seconds N] [--dump video.h265] [--test-input] [--test-clipboard BYTES]";

fn die(s: &str) -> ! { eprintln!("{s}"); std::process::exit(1) }

fn main() {
    let (mut hosts, mut key, mut mbps) = (vec![], None::<PathBuf>, 0u16);
    let (mut headless, mut seconds, mut dump, mut test_input, mut windowed) = (false, 0u64, None::<PathBuf>, false, false);
    let mut test_clip = 0usize;
    let mut args = std::env::args().skip(1);
    while let Some(a) = args.next() {
        let mut val = || args.next().unwrap_or_else(|| die(&format!("falta el valor de {a}\n{USAGE}")));
        match a.as_str() {
            "--host" => hosts.push(val()),
            "--key-file" => key = Some(val().into()),
            "--mbps" => mbps = val().parse().ok().filter(|m| (2..=500).contains(m)).unwrap_or_else(|| die(USAGE)),
            "--headless" => headless = true,
            "--seconds" => seconds = val().parse().unwrap_or_else(|_| die(USAGE)),
            "--dump" => dump = Some(val().into()),
            "--test-input" => test_input = true,
            "--test-clipboard" => test_clip = val().parse().unwrap_or_else(|_| die(USAGE)),
            "--windowed" => windowed = true,
            _ => die(USAGE),
        }
    }
    if hosts.is_empty() { die(USAGE); }
    let path = key.unwrap_or_else(|| std::env::current_exe().unwrap().with_file_name("key.txt"));
    let psk = std::fs::read_to_string(&path).ok().and_then(|s| proto::parse_key(&s))
        .unwrap_or_else(|| die(&format!("no hay una clave valida en {}", path.display())));

    let sh = net::Shared::new().unwrap_or_else(|e| die(&format!("UDP: {e}")));
    let (tx, rx) = channel();
    // Se conecta cuando ya hay quien reciba cursor y portapapeles
    let connect = { let sh = sh.clone(); move || std::thread::spawn(move || net::run(sh, hosts, psk, mbps, tx)) };

    if !headless {
        #[cfg(windows)]
        win::run(sh, rx, windowed, connect);
        #[cfg(not(windows))]
        { let _ = (windowed, connect); die("la ventana solo existe en Windows; usa --headless"); }
        #[cfg(windows)]
        return;
    }
    #[allow(unreachable_code)]
    {
        let mut file = dump.map(|p| std::fs::File::create(p).unwrap_or_else(|e| die(&e.to_string())));
        let t0 = net::now_us();
        let (mut tick, mut last) = (t0, net::Stats::default());
        let mut arrive = vec![];
        let probe: String = "aeñ€\n".chars().cycle().take(test_clip).collect();
        sh.on_blob({ let probe = probe.clone(); move |k, d| match k {
            blob::CURSOR => println!("cursor: {:?}", cursor::Image::parse(&d).map(|c| (c.w, c.h, c.hot))),
            _ => println!("portapapeles: {} bytes, {}", d.len(), if d == probe.as_bytes() { "identico al enviado" } else { "distinto" }),
        }});
        let net_thread = connect();
        let mut clip_sent = test_clip == 0;
        loop {
            match rx.recv_timeout(Duration::from_millis(100)) {
                Ok(f) => {
                    arrive.push(sh.stats.lock().unwrap().arrive_us);
                    if let Some(o) = file.as_mut() { o.write_all(&f.data).unwrap(); }
                }
                Err(RecvTimeoutError::Disconnected) => break,
                Err(RecvTimeoutError::Timeout) => {}
            }
            let now = net::now_us();
            if now - tick >= 1_000_000 {
                let s = sh.stats.lock().unwrap().clone();
                arrive.sort_unstable();
                let q = |p: usize| arrive.get((arrive.len() * p / 100).min(arrive.len().saturating_sub(1))).copied().unwrap_or(0) as f32 / 1e3;
                println!("{} {}x{} | {} fps | {:.0} Mbps | rtt {:.2} ms | codif. {:.1} ms | captura->cliente p50 {:.1} p95 {:.1} ms | nacks {} | keyframes pedidos {} {}",
                    if s.connected { &s.peer } else { "sin conexion" }, s.width, s.height, s.frames.saturating_sub(last.frames),
                    s.bytes.saturating_sub(last.bytes) as f32 * 8. / 1e6, s.rtt_us as f32 / 1e3, s.encode_us as f32 / 1e3,
                    q(50), q(95), s.nacks, s.keyframe_requests, s.error);
                arrive.clear();
                if !clip_sent { clip_sent = sh.send_clipboard(probe.clone()); }
                last = s;
                tick = now;
                if test_input {
                    for e in [net::Event { kind: net::MOVE, a: 0, x: 32768, y: 32768 },
                        net::Event { kind: net::KEY, a: 1, x: 0, y: 0 }, net::Event { kind: net::KEY, a: 0, x: 0, y: 0 },
                        net::Event { kind: net::SCROLL, a: 0, x: 0, y: 120 }, net::Event { kind: net::BUTTON, a: 0x80, x: 1, y: 2 },
                        net::Event { kind: net::RELEASE_ALL, a: 0, x: 0, y: 0 }] { sh.input(e); }
                }
            }
            if seconds > 0 && now - t0 > seconds * 1_000_000 { break; }
        }
        sh.close();
        let _ = net_thread.join();
    }
}
