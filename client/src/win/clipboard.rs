//! Texto del portapapeles de Windows, con saltos de linea normalizados a \n.
use windows::core::w;
use windows::Win32::Foundation::*;
use windows::Win32::System::{DataExchange::*, Memory::*, Ole::CF_UNICODETEXT};

pub fn sequence() -> u32 { unsafe { GetClipboardSequenceNumber() } }

struct Open;
impl Open {
    fn new(h: HWND) -> Option<Self> {
        for _ in 0..5 {
            if unsafe { OpenClipboard(Some(h)) }.is_ok() { return Some(Open); }
            std::thread::sleep(std::time::Duration::from_millis(2));
        }
        None
    }
}
impl Drop for Open { fn drop(&mut self) { unsafe { let _ = CloseClipboard(); } } }

/// Err si el portapapeles esta ocupado; None si no hay texto o su origen pidio no compartirlo.
pub fn read(h: HWND) -> Result<Option<String>, ()> {
    unsafe {
        let _open = Open::new(h).ok_or(())?;
        // Marca que usan los gestores de contrasenas
        let private = RegisterClipboardFormatW(w!("ExcludeClipboardContentFromMonitorProcessing"));
        if IsClipboardFormatAvailable(private).is_ok() { return Ok(None); }
        let Ok(d) = GetClipboardData(CF_UNICODETEXT.0 as u32) else { return Ok(None) };
        let g = HGLOBAL(d.0);
        let p = GlobalLock(g) as *const u16;
        if p.is_null() { return Ok(None); }
        let s = std::slice::from_raw_parts(p, GlobalSize(g) / 2);
        let t = String::from_utf16_lossy(&s[..s.iter().position(|c| *c == 0).unwrap_or(s.len())]);
        let _ = GlobalUnlock(g);
        Ok(Some(t.replace("\r\n", "\n")).filter(|t| !t.is_empty()))
    }
}

pub fn write(h: HWND, text: &str) -> bool {
    let u: Vec<u16> = text.replace("\r\n", "\n").replace('\n', "\r\n").encode_utf16().chain([0]).collect();
    unsafe {
        let Some(_open) = Open::new(h) else { return false };
        let Ok(g) = GlobalAlloc(GMEM_MOVEABLE, u.len() * 2) else { return false };
        let p = GlobalLock(g) as *mut u16;
        if p.is_null() { let _ = GlobalFree(Some(g)); return false; }
        std::ptr::copy_nonoverlapping(u.as_ptr(), p, u.len());
        let _ = GlobalUnlock(g);
        // Si SetClipboardData acepta el bloque, pasa a ser de Windows
        if EmptyClipboard().is_err() || SetClipboardData(CF_UNICODETEXT.0 as u32, Some(HANDLE(g.0))).is_err() {
            let _ = GlobalFree(Some(g));
            return false;
        }
        true
    }
}
