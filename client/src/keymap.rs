//! Scancode de PC (set 1) -> keycode de macOS, por posicion fisica.
/// Alt izq = Command, Windows = Option, AltGr = Option derecha, Ctrl = Control.
pub fn mac_key(sc: u32, ext: bool) -> Option<u16> {
    const N: u8 = 255;
    #[rustfmt::skip]
    const BASE: [u8; 0x59] = [
        N, 53, 18, 19, 20, 21, 23, 22, 26, 28, 25, 29, 27, 24, 51, 48,          // 00: Esc 1-0 - = Bksp Tab
        12, 13, 14, 15, 17, 16, 32, 34, 31, 35, 33, 30, 36, 59, 0, 1,           // 10: Q-P [ ] Enter Ctrl A S
        2, 3, 5, 4, 38, 40, 37, 41, 39, 50, 56, 42, 6, 7, 8, 9,                 // 20: D-L ; ' ` Shift \ Z-V
        11, 45, 46, 43, 47, 44, 60, 67, 55, 49, 57, 122, 120, 99, 118, 96,      // 30: B-/ Shift * Alt Esp Caps F1-F5
        97, 98, 100, 101, 109, N, N, 89, 91, 92, 78, 86, 87, 88, 69, 83,        // 40: F6-F10 numerico
        84, 85, 82, 65, N, N, 10, 103, 111,                                     // 50: numerico ISO F11 F12
    ];
    if ext && sc != 0x36 {
        return Some(match sc {
            0x1c => 76, 0x1d => 62, 0x35 => 75, 0x38 => 61, 0x47 => 115, 0x48 => 126, 0x49 => 116,
            0x4b => 123, 0x4d => 124, 0x4f => 119, 0x50 => 125, 0x51 => 121, 0x52 => 114, 0x53 => 117,
            0x5b | 0x5c => 58, 0x5d => 110,
            _ => return None,
        });
    }
    BASE.get(sc as usize).filter(|k| **k != N).map(|k| *k as u16)
}

#[test]
fn spot_checks() {
    for (sc, ext, mac) in [(0x1e, false, 0), (0x2c, false, 6), (0x39, false, 49), (0x38, false, 55), (0x3b, false, 122),
        (0x4a, false, 78), (0x4e, false, 69), (0x52, false, 82), (0x56, false, 10), (0x58, false, 111), (0x48, true, 126), (0x36, true, 60)] {
        assert_eq!(mac_key(sc, ext), Some(mac), "{sc:#x}");
    }
    assert_eq!(mac_key(0x45, false), None);
}
