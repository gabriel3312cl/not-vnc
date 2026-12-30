//! Donde se dibuja el video dentro de la ventana, y el mouse de vuelta a 0..65535.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Rect { pub x: f32, pub y: f32, pub w: f32, pub h: f32 }

pub fn fit(win: (u32, u32), video: (u32, u32), native: bool) -> Rect {
    if video.0 == 0 || video.1 == 0 { return Rect { x: 0., y: 0., w: 0., h: 0. }; }
    let (ww, wh, vw, vh) = (win.0 as f32, win.1 as f32, video.0 as f32, video.1 as f32);
    let k = if native { 1. } else { (ww / vw).min(wh / vh) };
    let (w, h) = ((vw * k).round(), (vh * k).round());
    Rect { x: ((ww - w) / 2.).floor(), y: ((wh - h) / 2.).floor(), w, h }
}

pub fn to_wire(r: Rect, x: i32, y: i32) -> Option<(u16, u16)> {
    if r.w < 2. || r.h < 2. { return None; }
    let f = |v: f32, o: f32, s: f32| (((v - o) / (s - 1.)).clamp(0., 1.) * 65535.).round() as u16;
    Some((f(x as f32, r.x, r.w), f(y as f32, r.y, r.h)))
}

#[test]
fn letterbox_and_corners() {
    let r = fit((3840, 2160), (3024, 1964), false);
    assert_eq!(r.h, 2160.);
    assert_eq!(to_wire(r, r.x as i32, 0), Some((0, 0)));
    assert_eq!(to_wire(r, (r.x + r.w) as i32 - 1, 2159), Some((65535, 65535)));
    assert_eq!(to_wire(r, 0, 0), Some((0, 0)));
    assert_eq!(fit((3840, 2160), (3024, 1964), true), Rect { x: 408., y: 98., w: 3024., h: 1964. });
}
