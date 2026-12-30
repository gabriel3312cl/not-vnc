//! Imagen del cursor del Mac, escalada al tamano con que se ve el video.
pub struct Image { pub w: usize, pub h: usize, pub hot: (usize, usize), /** BGRA premultiplicado */ pub px: Vec<u8> }

impl Image {
    pub fn parse(d: &[u8]) -> Option<Self> {
        let f = |i: usize| d.get(i..i + 2).map(|b| u16::from_le_bytes([b[0], b[1]]) as usize);
        let (hot, w, h) = ((f(0)?, f(2)?), f(4)?, f(6)?);
        if w == 0 || h == 0 || w > 256 || h > 256 || d.len() != 8 + w * h * 4 { return None; }
        Some(Image { w, h, hot, px: d[8..].to_vec() })
    }

    /// Promedia el area de origen de cada pixel (o interpola al ampliar).
    pub fn scaled(&self, k: f32) -> Self {
        let dim = |v: usize| ((v as f32 * k).round() as usize).clamp(1, 256);
        let (w, h) = (dim(self.w), dim(self.h));
        let (sx, sy) = (self.w as f32 / w as f32, self.h as f32 / h as f32);
        let at = |x: usize, y: usize, c: usize| self.px[(y.min(self.h - 1) * self.w + x.min(self.w - 1)) * 4 + c] as f32;
        let n = (sx.max(sy).ceil() as usize * 2).max(2);
        let mut px = Vec::with_capacity(w * h * 4);
        for y in 0..h { for x in 0..w { for c in 0..4 {
            let mut sum = 0.;
            for j in 0..n { for i in 0..n {
                let u = ((x as f32 + (i as f32 + 0.5) / n as f32) * sx - 0.5).max(0.);
                let v = ((y as f32 + (j as f32 + 0.5) / n as f32) * sy - 0.5).max(0.);
                let (iu, iv, fu, fv) = (u as usize, v as usize, u.fract(), v.fract());
                sum += (at(iu, iv, c) * (1. - fu) + at(iu + 1, iv, c) * fu) * (1. - fv)
                    + (at(iu, iv + 1, c) * (1. - fu) + at(iu + 1, iv + 1, c) * fu) * fv;
            }}
            px.push((sum / (n * n) as f32).round() as u8);
        }}}
        let hot = |v: usize, m: usize| ((v as f32 * k) as usize).min(m - 1);
        Image { w, h, hot: (hot(self.hot.0, w), hot(self.hot.1, h)), px }
    }

    /// Windows espera alfa sin premultiplicar.
    pub fn straight(&self) -> Vec<u8> {
        self.px.chunks_exact(4).flat_map(|p| {
            let a = p[3] as u32;
            let f = |c: u8| if a == 0 { 0 } else { (c as u32 * 255 / a).min(255) as u8 };
            [f(p[0]), f(p[1]), f(p[2]), p[3]]
        }).collect()
    }
}

#[test]
fn parse_scale_and_unpremultiply() {
    let mut d: Vec<u8> = [2u16, 2, 4, 4].iter().flat_map(|v| v.to_le_bytes()).collect();
    d.extend([64u8, 0, 128, 128].repeat(16));
    let i = Image::parse(&d).unwrap();
    for k in [0.5, 1., 2.] {
        let s = i.scaled(k);
        assert_eq!((s.w, s.hot.0), ((4. * k) as usize, (2. * k) as usize));
        assert_eq!(s.straight()[..4], [127, 0, 255, 128]);
    }
    assert!(Image::parse(&d[..20]).is_none());
}
