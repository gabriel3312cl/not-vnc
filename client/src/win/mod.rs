//! Ventana, captura de teclado y mouse, y panel de estadisticas.
mod clipboard;
mod nvdec;
mod render;

use crate::{blob, cursor::Image, keymap::mac_key, net::*, reassembly::Frame, view};
use std::sync::{atomic::{AtomicBool, AtomicU32, AtomicU64, Ordering::Relaxed}, mpsc::{Receiver, RecvTimeoutError}, Arc, Mutex, OnceLock};
use std::time::Duration;
use windows::core::{w, HSTRING};
use windows::Win32::Foundation::*;
use windows::Win32::Graphics::Gdi::*;
use windows::Win32::System::{DataExchange::AddClipboardFormatListener, LibraryLoader::GetModuleHandleW, Threading::*};
use windows::Win32::UI::{HiDpi::*, Input::KeyboardAndMouse::*, WindowsAndMessaging::*};

struct Ui {
    sh: Arc<Shared>,
    hwnd: AtomicU64,
    overlay: AtomicU64,
    size: AtomicU64,          // ancho << 32 | alto del area cliente
    native: AtomicBool,
    redraw: AtomicBool,
    mods: Mutex<[bool; 3]>,   // ctrl, alt, shift fisicos
    text: Mutex<String>,
    windowed: Mutex<Option<WINDOWPLACEMENT>>,
    cursor: Mutex<Option<Image>>,
    hcursor: AtomicU64,       // cursor del Mac ya convertido; 0 = flecha
    clip_in: Mutex<Option<String>>,
    clip_seen: AtomicU32,
    fitted: AtomicBool,
}
const APP_CURSOR: usize = 5;
const APP_CLIPBOARD: usize = 6;
static UI: OnceLock<Ui> = OnceLock::new();
static HELD: Mutex<[bool; 128]> = Mutex::new([false; 128]);
fn ui() -> &'static Ui { UI.get().unwrap() }
fn hwnd() -> HWND { HWND(ui().hwnd.load(Relaxed) as *mut _) }
fn overlay() -> HWND { HWND(ui().overlay.load(Relaxed) as *mut _) }
fn win_size() -> (u32, u32) { let s = ui().size.load(Relaxed); ((s >> 32) as u32, s as u32) }
fn rect() -> view::Rect {
    let s = ui().sh.stats.lock().unwrap();
    view::fit(win_size(), (s.width as u32, s.height as u32), ui().native.load(Relaxed))
}
fn release_all() {
    *HELD.lock().unwrap() = [false; 128];
    ui().sh.input(Event { kind: RELEASE_ALL, a: 0, x: 0, y: 0 });
}

fn fatal(msg: &str) -> ! {
    unsafe { MessageBoxW(None, &HSTRING::from(msg), w!("not-vnc"), MB_ICONERROR); }
    std::process::exit(1)
}

pub fn run(sh: Arc<Shared>, rx: Receiver<Frame>, windowed: bool, connect: impl FnOnce() -> std::thread::JoinHandle<()>) {
    let _ = UI.set(Ui { sh: sh.clone(), hwnd: 0.into(), overlay: 0.into(), size: 0.into(), native: false.into(),
        redraw: false.into(), mods: Mutex::default(), text: Mutex::new("Conectando...".into()), windowed: Mutex::new(None), cursor: Mutex::new(None), hcursor: 0.into(),
        clip_in: Mutex::new(None), clip_seen: clipboard::sequence().into(), fitted: false.into() });
    sh.on_blob(|kind, d| {
        let msg = match kind {
            blob::CURSOR => { let Some(i) = Image::parse(&d) else { return }; *ui().cursor.lock().unwrap() = Some(i); APP_CURSOR }
            _ => { let Ok(t) = String::from_utf8(d) else { return }; *ui().clip_in.lock().unwrap() = Some(t); APP_CLIPBOARD }
        };
        unsafe { let _ = PostMessageW(Some(hwnd()), WM_APP, WPARAM(msg), LPARAM(0)); }
    });
    if let Err(e) = unsafe { window_loop(rx, windowed, connect) } { fatal(&e.to_string()); }
    sh.close();
    // El hilo de video puede estar dentro del driver: se sale sin esperarlo
    std::process::exit(0);
}

unsafe fn window_loop(rx: Receiver<Frame>, windowed: bool, connect: impl FnOnce() -> std::thread::JoinHandle<()>) -> windows::core::Result<()> {
    let _ = SetProcessDpiAwarenessContext(DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2);
    let inst: HINSTANCE = GetModuleHandleW(None)?.into();
    let cursor = LoadCursorW(None, IDC_ARROW)?;
    RegisterClassW(&WNDCLASSW { lpfnWndProc: Some(main_proc), hInstance: inst, hCursor: cursor, lpszClassName: w!("not-vnc"), ..Default::default() });
    RegisterClassW(&WNDCLASSW { lpfnWndProc: Some(overlay_proc), hInstance: inst, lpszClassName: w!("not-vnc-stats"),
        hbrBackground: HBRUSH(GetStockObject(BLACK_BRUSH).0), ..Default::default() });
    let h = CreateWindowExW(WINDOW_EX_STYLE(0), w!("not-vnc"), w!("not-vnc"), WS_OVERLAPPEDWINDOW,
        CW_USEDEFAULT, CW_USEDEFAULT, 1600, 1040, None, None, Some(inst), None)?;
    ui().hwnd.store(h.0 as u64, Relaxed);
    let o = CreateWindowExW(WS_EX_LAYERED | WS_EX_TRANSPARENT | WS_EX_NOACTIVATE | WS_EX_TOOLWINDOW, w!("not-vnc-stats"), w!(""),
        WS_POPUP, 0, 0, 560, 92, Some(h), None, Some(inst), None)?;
    SetLayeredWindowAttributes(o, COLORREF(0), 190, LWA_ALPHA)?;
    ui().overlay.store(o.0 as u64, Relaxed);
    let _ = ShowWindow(h, SW_SHOW);
    if !windowed { toggle_fullscreen(); }
    place_overlay();
    let _ = ShowWindow(o, SW_SHOWNOACTIVATE);
    SetTimer(Some(h), 1, 500, None);
    AddClipboardFormatListener(h)?;
    let hook = SetWindowsHookExW(WH_KEYBOARD_LL, Some(key_hook), Some(inst), 0)?;
    std::thread::spawn(move || if let Err(e) = video_loop(rx) { fatal(&e) });
    connect();
    let mut m = MSG::default();
    while GetMessageW(&mut m, None, 0, 0).0 > 0 {
        let _ = TranslateMessage(&m);
        DispatchMessageW(&m);
    }
    let _ = UnhookWindowsHookEx(hook);
    Ok(())
}

/// Decodifica todos los frames (son dependientes), pero solo presenta el mas reciente.
fn video_loop(rx: Receiver<Frame>) -> Result<(), String> {
    unsafe { let _ = SetThreadPriority(GetCurrentThread(), THREAD_PRIORITY_HIGHEST); }
    let sh = &ui().sh;
    let (factory, adapter) = render::nvidia_adapter().ok_or("no se encontro una GPU NVIDIA")?;
    let mut r = render::Renderer::new(hwnd(), &factory, &adapter, win_size()).map_err(|e| format!("Direct3D: {e}"))?;
    let mut dec = nvdec::Decoder::new(&adapter)?;
    let mut errors = 0;
    loop {
        let mut frame = match rx.recv_timeout(Duration::from_millis(30)) {
            Ok(f) => Some(f),
            Err(RecvTimeoutError::Timeout) => None,
            Err(RecvTimeoutError::Disconnected) => return Ok(()),
        };
        let t0 = now_us();
        let mut shown = None;
        while let Some(f) = frame {
            match dec.decode(&f.data) {
                Ok(Some(size)) => {
                    if size != r.video { r.set_video(size, &mut dec)?; }
                    shown = Some(f.capture_us);
                    errors = 0;
                }
                Ok(None) => {}
                Err(e) => {
                    errors += 1;
                    if errors > 20 { return Err(format!("Decodificador: {e}")); }
                    sh.stats.lock().unwrap().error = e;
                    sh.need_key.store(true, Relaxed);
                }
            }
            frame = rx.try_recv().ok();
        }
        let resized = win_size() != r.win && win_size().0 > 0 && win_size().1 > 0;
        if shown.is_none() && !resized && !ui().redraw.swap(false, Relaxed) { continue; }
        r.resize(win_size()).map_err(|e| format!("Direct3D: {e}"))?;
        dec.copy_to_targets()?;
        let decoded = now_us();
        r.present(view::fit(r.win, r.video, ui().native.load(Relaxed))).map_err(|e| format!("Direct3D: {e}"))?;
        if let Some(c) = shown {
            let mut s = sh.stats.lock().unwrap();
            s.decode_us = decoded - t0;
            s.total_us = (now_us() as i64 + s.offset_us - c as i64).max(0) as u64;
            s.shown += 1;
        }
    }
}

unsafe fn toggle_fullscreen() {
    let h = hwnd();
    let mut saved = ui().windowed.lock().unwrap();
    if let Some(p) = saved.take() {
        drop(saved);
        SetWindowLongPtrW(h, GWL_STYLE, (WS_OVERLAPPEDWINDOW | WS_VISIBLE).0 as isize);
        let _ = SetWindowPlacement(h, &p);
        let _ = SetWindowPos(h, None, 0, 0, 0, 0, SWP_NOMOVE | SWP_NOSIZE | SWP_NOZORDER | SWP_FRAMECHANGED);
    } else {
        let mut p = WINDOWPLACEMENT { length: size_of::<WINDOWPLACEMENT>() as u32, ..Default::default() };
        let _ = GetWindowPlacement(h, &mut p);
        *saved = Some(p);
        drop(saved);
        let mut mi = MONITORINFO { cbSize: size_of::<MONITORINFO>() as u32, ..Default::default() };
        let _ = GetMonitorInfoW(MonitorFromWindow(h, MONITOR_DEFAULTTONEAREST), &mut mi);
        let r = mi.rcMonitor;
        SetWindowLongPtrW(h, GWL_STYLE, (WS_POPUP | WS_VISIBLE).0 as isize);
        let _ = SetWindowPos(h, Some(HWND_TOP), r.left, r.top, r.right - r.left, r.bottom - r.top, SWP_FRAMECHANGED);
    }
}

/// Rehace el cursor de Windows con la imagen del Mac, al tamano con que se ve el video.
unsafe fn update_cursor() {
    let video_w = ui().sh.stats.lock().unwrap().width as f32;
    let k = if video_w > 0. { (rect().w / video_w).clamp(0.4, 2.) } else { 1. };
    let Some(img) = ui().cursor.lock().unwrap().as_ref().map(|i| i.scaled(k)) else { return };
    let info = BITMAPINFO { bmiHeader: BITMAPINFOHEADER {
        biSize: size_of::<BITMAPINFOHEADER>() as u32, biWidth: img.w as i32, biHeight: -(img.h as i32),
        biPlanes: 1, biBitCount: 32, ..Default::default() }, ..Default::default() };
    let mut bits = std::ptr::null_mut();
    let Ok(color) = CreateDIBSection(None, &info, DIB_RGB_COLORS, &mut bits, None, 0) else { return };
    let px = img.straight();
    std::ptr::copy_nonoverlapping(px.as_ptr(), bits.cast(), px.len());
    let zeros = vec![0u8; img.w.div_ceil(16) * 2 * img.h];
    let mask = CreateBitmap(img.w as i32, img.h as i32, 1, 1, Some(zeros.as_ptr().cast()));
    let made = CreateIconIndirect(&ICONINFO { fIcon: false.into(), xHotspot: img.hot.0 as u32, yHotspot: img.hot.1 as u32,
        hbmMask: mask, hbmColor: color });
    let _ = DeleteObject(color.into());
    let _ = DeleteObject(mask.into());
    let Ok(new) = made else { return };
    let old = ui().hcursor.swap(new.0 as u64, Relaxed);
    let mut p = POINT::default();
    if GetCursorPos(&mut p).is_ok() && WindowFromPoint(p) == hwnd() {
        let mut r = RECT::default();
        let inside = ScreenToClient(hwnd(), &mut p).as_bool() && GetClientRect(hwnd(), &mut r).is_ok() && PtInRect(&r, p).as_bool();
        if inside { SetCursor(Some(HCURSOR(new.0))); }
    }
    if old != 0 { let _ = DestroyCursor(HCURSOR(old as *mut _)); }
}

/// Envia el texto copiado en el PC, solo cuando la ventana esta activa.
unsafe fn sync_clipboard() {
    let seq = clipboard::sequence();
    if GetForegroundWindow() != hwnd() || seq == ui().clip_seen.load(Relaxed) || !ui().sh.stats.lock().unwrap().connected { return; }
    match clipboard::read(hwnd()) {
        Err(()) => return, // ocupado por otra aplicacion: se reintenta
        Ok(Some(t)) if t.len() <= blob::MAX_BYTES => if !ui().sh.send_clipboard(t) { return; },
        Ok(_) => {}
    }
    ui().clip_seen.store(seq, Relaxed);
}

/// En modo ventana, adopta la proporcion del Mac sin salirse del monitor.
unsafe fn fit_window() {
    let (w, h) = { let s = ui().sh.stats.lock().unwrap(); (s.width as f32, s.height as f32) };
    if w == 0. || h == 0. || ui().windowed.lock().unwrap().is_some() || ui().fitted.swap(true, Relaxed) { return; }
    let mut mi = MONITORINFO { cbSize: size_of::<MONITORINFO>() as u32, ..Default::default() };
    if !GetMonitorInfoW(MonitorFromWindow(hwnd(), MONITOR_DEFAULTTONEAREST), &mut mi).as_bool() { return; }
    let a = mi.rcWork;
    let (aw, ah) = ((a.right - a.left) as f32, (a.bottom - a.top) as f32);
    let k = (aw * 0.85 / w).min(ah * 0.85 / h).min(1.);
    let mut r = RECT { left: 0, top: 0, right: (w * k) as i32, bottom: (h * k) as i32 };
    let _ = AdjustWindowRectExForDpi(&mut r, WS_OVERLAPPEDWINDOW, false, WINDOW_EX_STYLE(0), GetDpiForWindow(hwnd()));
    let (ww, wh) = (r.right - r.left, r.bottom - r.top);
    let _ = SetWindowPos(hwnd(), None, a.left + (aw as i32 - ww) / 2, a.top + (ah as i32 - wh) / 2, ww, wh, SWP_NOZORDER | SWP_NOACTIVATE);
}

unsafe fn place_overlay() {
    let mut p = POINT { x: 16, y: 16 };
    let _ = ClientToScreen(hwnd(), &mut p);
    let _ = SetWindowPos(overlay(), None, p.x, p.y, 0, 0, SWP_NOSIZE | SWP_NOZORDER | SWP_NOACTIVATE);
}

unsafe fn update_stats() {
    static LAST: Mutex<(u64, u64, u64)> = Mutex::new((0, 0, 0)); // hora, mostrados, bytes
    let s = ui().sh.stats.lock().unwrap().clone();
    let now = now_us();
    let mut l = LAST.lock().unwrap();
    let dt = (now - l.0).max(1) as f32 / 1e6;
    let ms = |v: u64| v as f32 / 1e3;
    let text = if s.connected {
        format!("Total {:.1} ms (captura -> Present)   {:.0} fps\ncodificar {:.1}   red y cola {:.1}   decodificar {:.1}   rtt {:.1} ms\n{:.0} / {} Mbps   {}x{}   reenvios {}   {}",
            ms(s.total_us), s.shown.saturating_sub(l.1) as f32 / dt, ms(s.encode_us), ms(s.arrive_us.saturating_sub(s.encode_us)),
            ms(s.decode_us), ms(s.rtt_us), s.bytes.saturating_sub(l.2) as f32 * 8. / 1e6 / dt, s.mbps_target, s.width, s.height, s.nacks, s.error)
    } else { format!("Conectando...\n{}", s.error) };
    *l = (now, s.shown, s.bytes);
    *ui().text.lock().unwrap() = text;
    let _ = InvalidateRect(Some(overlay()), None, true);
}

/// Con la ventana activa todo el teclado va al Mac, incluidas Windows y Alt+Tab.
unsafe extern "system" fn key_hook(code: i32, wp: WPARAM, lp: LPARAM) -> LRESULT {
    if code != HC_ACTION as i32 || GetForegroundWindow() != hwnd() { return CallNextHookEx(None, code, wp, lp); }
    let k = &*(lp.0 as *const KBDLLHOOKSTRUCT);
    if k.scanCode > 0xff { return LRESULT(1); } // Ctrl y Shift ficticios que Windows agrega con AltGr y el numerico
    let down = !k.flags.contains(LLKHF_UP);
    let mods = {
        let mut m = ui().mods.lock().unwrap();
        match k.scanCode { 0x1d => m[0] = down, 0x38 => m[1] = down, 0x2a | 0x36 => m[2] = down, _ => {} }
        *m
    };
    if mods == [true; 3] && down {
        let action = match k.vkCode { 0x51 => 1, 0x46 => 2, 0x53 => 3, 0x5a => 4, _ => 0 }; // Q F S Z
        if action > 0 {
            release_all();
            let _ = PostMessageW(Some(hwnd()), WM_APP, WPARAM(action), LPARAM(0));
            return LRESULT(1);
        }
    }
    if let Some(c) = mac_key(k.scanCode, k.flags.contains(LLKHF_EXTENDED)) {
        let was = std::mem::replace(&mut HELD.lock().unwrap()[c as usize & 127], down);
        ui().sh.input(Event { kind: KEY, a: if !down { 0 } else if was { 2 } else { 1 }, x: c, y: 0 });
    }
    LRESULT(1)
}

unsafe extern "system" fn main_proc(h: HWND, msg: u32, wp: WPARAM, lp: LPARAM) -> LRESULT {
    let (x, y) = (lp.0 as i16 as i32, (lp.0 >> 16) as i16 as i32);
    let mouse = |kind, a| if let Some((x, y)) = view::to_wire(rect(), x, y) { ui().sh.input(Event { kind, a, x, y }); };
    match msg {
        WM_MOUSEMOVE => mouse(MOVE, 0),
        WM_LBUTTONDOWN | WM_RBUTTONDOWN | WM_MBUTTONDOWN => {
            SetCapture(h);
            mouse(BUTTON, 0x80 | match msg { WM_LBUTTONDOWN => 0, WM_RBUTTONDOWN => 1, _ => 2 });
        }
        WM_LBUTTONUP | WM_RBUTTONUP | WM_MBUTTONUP => {
            if wp.0 & 0x13 == 0 { let _ = ReleaseCapture(); }
            mouse(BUTTON, match msg { WM_LBUTTONUP => 0, WM_RBUTTONUP => 1, _ => 2 });
        }
        WM_MOUSEWHEEL => ui().sh.input(Event { kind: SCROLL, a: 0, x: 0, y: (wp.0 >> 16) as u16 }),
        WM_MOUSEHWHEEL => ui().sh.input(Event { kind: SCROLL, a: 0, x: (wp.0 >> 16) as u16, y: 0 }),
        WM_KILLFOCUS => { *ui().mods.lock().unwrap() = [false; 3]; release_all(); }
        WM_SIZE => {
            ui().size.store((lp.0 as u64 & 0xffff) << 32 | (lp.0 as u64 >> 16 & 0xffff), Relaxed);
            if overlay().0 as usize != 0 { place_overlay(); update_cursor(); }
        }
        WM_MOVE => if overlay().0 as usize != 0 { place_overlay() },
        WM_TIMER => { update_stats(); fit_window(); sync_clipboard(); }
        WM_SETFOCUS => sync_clipboard(),
        WM_CLIPBOARDUPDATE => sync_clipboard(),
        WM_SETCURSOR if lp.0 as u32 & 0xffff == HTCLIENT && ui().hcursor.load(Relaxed) != 0 => {
            SetCursor(Some(HCURSOR(ui().hcursor.load(Relaxed) as *mut _)));
            return LRESULT(1);
        }
        WM_APP => match wp.0 {
            1 => { let _ = DestroyWindow(h); }
            2 => toggle_fullscreen(),
            3 => { let _ = ShowWindow(overlay(), if IsWindowVisible(overlay()).as_bool() { SW_HIDE } else { SW_SHOWNOACTIVATE }); }
            APP_CURSOR => update_cursor(),
            APP_CLIPBOARD => if let Some(t) = ui().clip_in.lock().unwrap().take() {
                if clipboard::write(h, &t) { ui().clip_seen.store(clipboard::sequence(), Relaxed); }
            },
            _ => { ui().native.fetch_xor(true, Relaxed); ui().redraw.store(true, Relaxed); update_cursor(); }
        },
        WM_PAINT => { let _ = ValidateRect(Some(h), None); ui().redraw.store(true, Relaxed); }
        WM_ERASEBKGND => return LRESULT(1),
        WM_DESTROY => PostQuitMessage(0),
        _ => return DefWindowProcW(h, msg, wp, lp),
    }
    LRESULT(0)
}

unsafe extern "system" fn overlay_proc(h: HWND, msg: u32, wp: WPARAM, lp: LPARAM) -> LRESULT {
    if msg != WM_PAINT { return DefWindowProcW(h, msg, wp, lp); }
    let mut ps = PAINTSTRUCT::default();
    let dc = BeginPaint(h, &mut ps);
    SetTextColor(dc, COLORREF(0xffffff));
    SetBkMode(dc, TRANSPARENT);
    let mut r = RECT { left: 12, top: 10, right: 550, bottom: 88 };
    let mut t: Vec<u16> = ui().text.lock().unwrap().encode_utf16().collect();
    DrawTextW(dc, &mut t, &mut r, DT_LEFT | DT_TOP);
    let _ = EndPaint(h, &ps);
    LRESULT(0)
}
