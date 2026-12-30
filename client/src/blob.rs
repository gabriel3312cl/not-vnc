//! Envio fiable de bloques pequenos (portapapeles y cursor). Formato en docs/protocol.md.
pub const CLIPBOARD: u8 = 0;
pub const CURSOR: u8 = 1;
const CHUNK: usize = 1100;
const MAX_CHUNKS: usize = 1000;
pub const MAX_BYTES: usize = CHUNK * MAX_CHUNKS;

#[derive(Default)]
pub struct Sender { id: u32, data: Vec<u8>, sent_at: Vec<Option<u64>>, expires: u64 }

impl Sender {
    pub fn set(&mut self, data: Vec<u8>, now: u64) {
        if data.len() > MAX_BYTES { return; }
        self.id += 1;
        self.sent_at = vec![Some(0); data.len().div_ceil(CHUNK).max(1)];
        self.data = data;
        self.expires = now + 10_000_000;
    }
    pub fn ack(&mut self, id: u32, i: usize) {
        if id == self.id { if let Some(s) = self.sent_at.get_mut(i) { *s = None; } }
    }
    /// Contenido (clase, id, indice, total, datos) de los fragmentos por enviar ahora.
    pub fn due(&mut self, kind: u8, now: u64) -> Vec<Vec<u8>> {
        if now >= self.expires { return vec![]; }
        let n = self.sent_at.len();
        let (id, data) = (self.id, &self.data);
        self.sent_at.iter_mut().enumerate()
            .filter(|(_, s)| s.is_some_and(|t| now - t > 150_000)).take(48)
            .map(|(i, s)| {
                *s = Some(now);
                let mut m = vec![kind];
                m.extend(id.to_le_bytes());
                m.extend((i as u16).to_le_bytes());
                m.extend((n as u16).to_le_bytes());
                m.extend(&data[i * CHUNK..((i + 1) * CHUNK).min(data.len())]);
                m
            }).collect()
    }
}

#[derive(Default)]
pub struct Receiver { id: u32, parts: Vec<Option<Vec<u8>>> }

impl Receiver {
    /// `d` empieza en el id. Devuelve (id, indice) para el acuse y el bloque al completarse, una sola vez.
    pub fn push(&mut self, d: &[u8]) -> Option<((u32, u16), Option<Vec<u8>>)> {
        if d.len() < 8 { return None; }
        let id = u32::from_le_bytes(d[..4].try_into().unwrap());
        let (i, n) = (u16::from_le_bytes([d[4], d[5]]), u16::from_le_bytes([d[6], d[7]]) as usize);
        if id == 0 || n == 0 || n > MAX_CHUNKS || i as usize >= n { return None; }
        let ack = (id, i);
        if id > self.id { self.id = id; self.parts = vec![None; n]; }
        if id < self.id || self.parts.len() != n || self.parts[i as usize].is_some() { return Some((ack, None)); }
        self.parts[i as usize] = Some(d[8..].to_vec());
        let done = self.parts.iter().all(Option::is_some);
        Some((ack, done.then(|| self.parts.iter().flatten().flatten().copied().collect())))
    }
}

#[test]
fn survives_loss_and_replaces_old() {
    let (mut tx, mut rx) = (Sender::default(), Receiver::default());
    let data: Vec<u8> = (0..200_000u32).map(|i| i as u8).collect();
    tx.set(vec![1; 50_000], 1_000_000);
    let old = tx.due(CLIPBOARD, 1_000_000);
    tx.set(data.clone(), 1_000_000);
    let (mut now, mut got, mut k) = (1_000_000, None, 0);
    while got.is_none() {
        assert!(now < 11_000_000, "no converge");
        for m in tx.due(CLIPBOARD, now) {
            k += 1;
            if k % 3 == 0 { continue; }                 // se pierde el fragmento
            let (ack, done) = rx.push(&m[1..]).unwrap();
            if k % 5 != 0 { tx.ack(ack.0, ack.1 as usize); }  // se pierde el acuse
            if done.is_some() { assert!(got.is_none()); got = done; }
        }
        now += 200_000;
    }
    assert_eq!(got.unwrap(), data);
    assert!(rx.push(&old[0][1..]).unwrap().1.is_none());
    tx.set(vec![], now);
    assert_eq!(rx.push(&tx.due(CLIPBOARD, now)[0][1..]).unwrap().1, Some(vec![]));
}
