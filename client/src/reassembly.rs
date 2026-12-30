//! Reconstruye frames en orden y decide que pedir de nuevo.
use std::collections::BTreeMap;

#[derive(Debug, Clone, PartialEq)]
pub struct Frame { pub id: u32, pub key: bool, pub capture_us: u64, pub encode_us: u32, pub data: Vec<u8> }

struct Part { shards: Vec<Option<Vec<u8>>>, got: usize, key: bool, capture_us: u64, encode_us: u32, last_rx: u64, last_nack: u64 }
impl Part { fn done(&self) -> bool { self.got == self.shards.len() } }

#[derive(Default)]
pub struct Reassembler {
    next: Option<u32>,
    max_seen: u32,
    parts: BTreeMap<u32, Part>,
    absent_nack: BTreeMap<u32, u64>,
    blocked_since: Option<u64>,
}

fn u16le(d: &[u8], i: usize) -> u16 { u16::from_le_bytes([d[i], d[i + 1]]) }

impl Reassembler {
    /// Contenido de un mensaje de video, sin el byte de tipo.
    pub fn push(&mut self, d: &[u8], now: u64) {
        if d.len() < 21 { return; }
        let id = u32::from_le_bytes(d[0..4].try_into().unwrap());
        let (idx, n) = (u16le(d, 4) as usize, u16le(d, 6) as usize);
        if n == 0 || idx >= n || self.next.is_some_and(|x| id < x) { return; }
        self.max_seen = self.max_seen.max(id);
        let p = self.parts.entry(id).or_insert_with(|| Part {
            shards: vec![None; n], got: 0, key: d[8] & 1 == 1,
            capture_us: u64::from_le_bytes(d[9..17].try_into().unwrap()),
            encode_us: u32::from_le_bytes(d[17..21].try_into().unwrap()),
            last_rx: now, last_nack: 0,
        });
        if p.shards.len() != n { return; }
        p.last_rx = now;
        if p.shards[idx].is_none() { p.shards[idx] = Some(d[21..].to_vec()); p.got += 1; }
        if self.parts.len() > 128 { *self = Self { max_seen: self.max_seen, ..Self::default() }; }
    }

    /// El host informa su ultimo frame: detecta la perdida del ultimo con pantalla quieta.
    pub fn announce(&mut self, last: u32) {
        if self.next.is_some() { self.max_seen = self.max_seen.max(last); }
    }

    pub fn waiting_first(&self) -> bool { self.next.is_none() }

    pub fn pop(&mut self) -> Option<Frame> {
        let ready = self.next.filter(|n| self.parts.get(n).is_some_and(Part::done));
        let id = ready.or_else(|| self.parts.iter().find(|(_, p)| p.key && p.done()).map(|(i, _)| *i))?;
        let p = self.parts.remove(&id)?;
        self.parts = self.parts.split_off(&id);
        self.absent_nack = self.absent_nack.split_off(&id);
        self.next = Some(id + 1);
        self.blocked_since = None;
        Some(Frame { id, key: p.key, capture_us: p.capture_us, encode_us: p.encode_us,
            data: p.shards.into_iter().flatten().flatten().collect() })
    }

    /// Fragmentos que faltan (lista vacia = frame entero).
    pub fn nacks(&mut self, now: u64, rtt: u64) -> Vec<(u32, Vec<u16>)> {
        // Antes del primer frame solo interesa completar un keyframe
        let Some(next) = self.next.or_else(|| self.parts.iter().find(|(_, p)| p.key).map(|(i, _)| *i)) else {
            return vec![];
        };
        if self.max_seen < next { return vec![]; }
        self.blocked_since.get_or_insert(now);
        let retry = (rtt * 3 / 2).max(8_000);
        let mut out = vec![];
        for id in next..=self.max_seen.min(next + 16) {
            match self.parts.get_mut(&id) {
                Some(p) if p.done() => {}
                Some(p) => {
                    let quiet = now.saturating_sub(p.last_rx) > 3_000 || id < self.max_seen;
                    if quiet && now.saturating_sub(p.last_nack) > retry {
                        p.last_nack = now;
                        out.push((id, p.shards.iter().enumerate().filter(|(_, s)| s.is_none())
                            .map(|(i, _)| i as u16).take(500).collect()));
                    }
                }
                None => {
                    // Se espera un ciclo: pong y video pueden llegar desordenados
                    let t = self.absent_nack.entry(id).or_insert_with(|| now.saturating_sub(retry) + 4_000);
                    if now.saturating_sub(*t) > retry { *t = now; out.push((id, vec![])); }
                }
            }
        }
        out
    }

    pub fn stalled(&self, now: u64, rtt: u64) -> bool {
        self.blocked_since.is_some_and(|t| now.saturating_sub(t) > 150_000 + 2 * rtt)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    fn shard(id: u32, i: u16, n: u16, key: bool) -> Vec<u8> {
        let mut d = id.to_le_bytes().to_vec();
        d.extend(i.to_le_bytes());
        d.extend(n.to_le_bytes());
        d.push(key as u8);
        d.extend(7u64.to_le_bytes());
        d.extend(9u32.to_le_bytes());
        d.extend([i as u8; 3]);
        d
    }
    #[test]
    fn reorders_and_joins() {
        let mut r = Reassembler::default();
        r.push(&shard(1, 1, 2, true), 0);
        assert!(r.pop().is_none());
        r.push(&shard(2, 0, 1, false), 0);
        r.push(&shard(1, 0, 2, true), 0);
        assert_eq!(r.pop().unwrap().data, [0, 0, 0, 1, 1, 1]);
        assert_eq!(r.pop().unwrap().id, 2);
        assert!(r.pop().is_none());
    }
    #[test]
    fn never_starts_without_keyframe() {
        let mut r = Reassembler::default();
        r.push(&shard(5, 0, 1, false), 0);
        assert!(r.pop().is_none());
    }
    #[test]
    fn nacks_missing_shard_and_whole_frame() {
        let mut r = Reassembler::default();
        r.push(&shard(1, 0, 1, true), 0);
        r.pop();
        r.push(&shard(2, 0, 3, false), 100_000);
        r.announce(3);
        assert_eq!(r.nacks(100_000, 1000), vec![(2, vec![1, 2])]);
        assert_eq!(r.nacks(105_000, 1000), vec![(3, vec![])]);
        assert!(r.nacks(106_000, 1000).is_empty());
    }
    #[test]
    fn repairs_first_keyframe() {
        let mut r = Reassembler::default();
        r.push(&shard(1, 0, 2, true), 100_000);
        assert_eq!(r.nacks(110_000, 1000), vec![(1, vec![1])]);
        r.push(&shard(1, 1, 2, true), 111_000);
        assert_eq!(r.pop().unwrap().id, 1);
    }
    #[test]
    fn jumps_to_later_keyframe() {
        let mut r = Reassembler::default();
        r.push(&shard(1, 0, 1, true), 0);
        r.pop();
        r.push(&shard(3, 0, 1, false), 0);
        assert!(r.pop().is_none());
        assert!(r.nacks(1_000, 0).len() <= 1);
        assert!(r.stalled(200_000, 0));
        r.push(&shard(4, 0, 1, true), 0);
        assert_eq!(r.pop().unwrap().id, 4);
        assert!(!r.stalled(900_000, 0));
    }
}
