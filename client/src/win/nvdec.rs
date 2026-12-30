//! NVDEC mediante nvcuvid.dll y nvcuda.dll, que instala el driver de NVIDIA.
//! Estructuras segun nv-codec-headers; los tamanos se comprueban al compilar.
#![allow(non_snake_case)]
use std::ffi::{c_char, c_int, c_void, CStr};
use std::ptr::{null, null_mut};
use windows::core::{Interface, PCSTR};
use windows::Win32::Graphics::{Direct3D11::ID3D11Texture2D, Dxgi::IDXGIAdapter1};
use windows::Win32::System::LibraryLoader::{GetProcAddress, LoadLibraryExA, LOAD_LIBRARY_SEARCH_SYSTEM32};

type Handle = *mut c_void;
type R = c_int;

#[repr(C)]
struct VideoFormat {
    codec: c_int, frame_rate: [u32; 2], progressive: u8, depth_luma: u8, depth_chroma: u8, min_surfaces: u8,
    coded_width: u32, coded_height: u32, display: [c_int; 4], chroma: c_int, bitrate: u32, aspect: [c_int; 2],
    signal: [u8; 4], seqhdr_len: u32,
}
#[repr(C)]
struct ParserParams {
    codec: c_int, max_surfaces: u32, clock: u32, error_threshold: u32, max_display_delay: u32, flags: u32,
    reserved1: [u32; 4], user: Handle,
    sequence: Option<unsafe extern "system" fn(Handle, *mut VideoFormat) -> c_int>,
    decode: Option<unsafe extern "system" fn(Handle, Handle) -> c_int>,
    display: Option<unsafe extern "system" fn(Handle, *mut DispInfo) -> c_int>,
    operating_point: Handle, sei: Handle, reserved2: [Handle; 5], ext: Handle,
}
#[repr(C)]
struct CreateInfo {
    width: u32, height: u32, surfaces: u32, codec: c_int, chroma: c_int, flags: u32, depth: u32, intra_only: u32,
    max_width: u32, max_height: u32, reserved1: u32, display: [i16; 4], output_format: c_int, deinterlace: c_int,
    target_width: u32, target_height: u32, output_surfaces: u32, lock: Handle, target_rect: [i16; 4],
    histogram: u32, features: u32, reserved2: [u32; 3],
}
#[repr(C)]
struct ProcParams {
    progressive: c_int, second_field: c_int, top_first: c_int, unpaired: c_int, reserved_flags: u32, zero: u32,
    raw_in: u64, raw_in_pitch: u32, raw_in_format: u32, raw_out: u64, raw_out_pitch: u32, reserved1: u32,
    stream: Handle, reserved: [u32; 46], histogram: Handle, ext: Handle,
}
#[repr(C)]
struct Packet { flags: u32, size: u32, payload: *const u8, timestamp: i64 }
#[repr(C)]
#[derive(Clone, Copy)]
struct DispInfo { index: c_int, progressive: c_int, top_first: c_int, repeat: c_int, timestamp: i64 }
#[repr(C)]
struct Memcpy2D {
    src_x: usize, src_y: usize, src_type: c_int, src_host: Handle, src_device: u64, src_array: Handle, src_pitch: usize,
    dst_x: usize, dst_y: usize, dst_type: c_int, dst_host: Handle, dst_device: u64, dst_array: Handle, dst_pitch: usize,
    width_bytes: usize, height: usize,
}
const _: () = {
    use std::mem::{offset_of, size_of};
    assert!(size_of::<VideoFormat>() == 64 && offset_of!(VideoFormat, display) == 24 && offset_of!(VideoFormat, signal) == 56);
    assert!(size_of::<ParserParams>() == 136 && offset_of!(ParserParams, user) == 40 && offset_of!(ParserParams, ext) == 128);
    assert!(size_of::<CreateInfo>() == 112 && offset_of!(CreateInfo, lock) == 72 && offset_of!(CreateInfo, target_rect) == 80);
    assert!(size_of::<ProcParams>() == 264 && offset_of!(ProcParams, stream) == 56 && offset_of!(ProcParams, histogram) == 248);
    assert!(size_of::<Packet>() == 24 && size_of::<DispInfo>() == 24);
    assert!(size_of::<Memcpy2D>() == 128 && offset_of!(Memcpy2D, dst_array) == 96);
};
const HEVC: c_int = 8;
const YUV420: c_int = 1;

macro_rules! api {
    ($($dll:ident { $($name:ident = $sym:literal ($($t:ty),*);)* })*) => {
        struct Api { $($($name: unsafe extern "system" fn($($t),*) -> R,)*)* }
        impl Api {
            unsafe fn load() -> Result<Self, String> {
                $(let $dll = LoadLibraryExA(PCSTR(concat!(stringify!($dll), ".dll\0").as_ptr()), None, LOAD_LIBRARY_SEARCH_SYSTEM32)
                    .map_err(|e| format!("{}.dll no disponible, instala el driver de NVIDIA: {e}", stringify!($dll)))?;)*
                Ok(Api { $($($name: std::mem::transmute::<unsafe extern "system" fn() -> isize, unsafe extern "system" fn($($t),*) -> R>(
                    GetProcAddress($dll, PCSTR(concat!($sym, "\0").as_ptr())).ok_or(concat!("el driver no tiene ", $sym))?),)*)* })
            }
        }
    };
}
api! {
    nvcuda {
        init = "cuInit"(u32);
        d3d11_device = "cuD3D11GetDevice"(*mut c_int, Handle);
        ctx_create = "cuCtxCreate_v2"(*mut Handle, u32, c_int);
        memcpy2d = "cuMemcpy2D_v2"(*const Memcpy2D);
        register = "cuGraphicsD3D11RegisterResource"(*mut Handle, Handle, u32);
        unregister = "cuGraphicsUnregisterResource"(Handle);
        map = "cuGraphicsMapResources"(u32, *mut Handle, Handle);
        unmap = "cuGraphicsUnmapResources"(u32, *mut Handle, Handle);
        mapped_array = "cuGraphicsSubResourceGetMappedArray"(*mut Handle, Handle, u32, u32);
        error_name = "cuGetErrorName"(R, *mut *const c_char);
    }
    nvcuvid {
        create_parser = "cuvidCreateVideoParser"(*mut Handle, *mut ParserParams);
        parse = "cuvidParseVideoData"(Handle, *mut Packet);
        create_decoder = "cuvidCreateDecoder"(*mut Handle, *mut CreateInfo);
        destroy_decoder = "cuvidDestroyDecoder"(Handle);
        decode = "cuvidDecodePicture"(Handle, Handle);
        map_frame = "cuvidMapVideoFrame64"(Handle, c_int, *mut u64, *mut u32, *mut ProcParams);
        unmap_frame = "cuvidUnmapVideoFrame64"(Handle, u64);
    }
}

impl Api {
    fn check(&self, what: &str, r: R) -> Result<(), String> {
        if r == 0 { return Ok(()); }
        let mut p = null();
        let name = unsafe {
            (self.error_name)(r, &mut p);
            if p.is_null() { r.to_string() } else { CStr::from_ptr(p).to_string_lossy().into_owned() }
        };
        Err(format!("{what}: {name}"))
    }
}

/// Estado que ven los callbacks del parser.
struct State { api: Api, decoder: Handle, size: (u32, u32), ready: Option<DispInfo>, error: Option<String> }

pub struct Decoder { state: Box<State>, parser: Handle, resources: Vec<Handle> }

unsafe extern "system" fn on_sequence(u: Handle, f: *mut VideoFormat) -> c_int {
    let (s, f) = (&mut *(u as *mut State), &*f);
    if f.chroma != YUV420 || f.depth_luma != 0 {
        s.error = Some("formato de video no soportado".into());
        return 0;
    }
    if !s.decoder.is_null() { (s.api.destroy_decoder)(s.decoder); s.decoder = null_mut(); }
    let [l, t, r, b] = f.display;
    s.size = ((r - l) as u32, (b - t) as u32);
    let surfaces = f.min_surfaces as u32 + 3;
    let mut c = CreateInfo {
        width: f.coded_width, height: f.coded_height, surfaces, codec: f.codec, chroma: f.chroma, flags: 4, depth: 0,
        intra_only: 0, max_width: f.coded_width, max_height: f.coded_height, reserved1: 0,
        display: [l as i16, t as i16, r as i16, b as i16], output_format: 0, deinterlace: 0,
        target_width: s.size.0, target_height: s.size.1, output_surfaces: 2, lock: null_mut(), target_rect: [0; 4],
        histogram: 0, features: 0, reserved2: [0; 3],
    };
    match s.api.check("cuvidCreateDecoder", (s.api.create_decoder)(&mut s.decoder, &mut c)) {
        Ok(()) => surfaces as c_int,
        Err(e) => { s.error = Some(e); 0 }
    }
}
unsafe extern "system" fn on_decode(u: Handle, pic: Handle) -> c_int {
    let s = &mut *(u as *mut State);
    if s.decoder.is_null() { return 0; }
    match s.api.check("cuvidDecodePicture", (s.api.decode)(s.decoder, pic)) {
        Ok(()) => 1,
        Err(e) => { s.error = Some(e); 0 }
    }
}
unsafe extern "system" fn on_display(u: Handle, d: *mut DispInfo) -> c_int {
    if !d.is_null() { (*(u as *mut State)).ready = Some(*d); }
    1
}

impl Decoder {
    /// Todo el uso posterior debe ser en el hilo que llama, donde queda activo el contexto CUDA.
    pub fn new(adapter: &IDXGIAdapter1) -> Result<Self, String> {
        unsafe {
            let api = Api::load()?;
            api.check("cuInit", (api.init)(0))?;
            let (mut dev, mut ctx) = (0, null_mut());
            api.check("cuD3D11GetDevice", (api.d3d11_device)(&mut dev, adapter.as_raw()))?;
            api.check("cuCtxCreate", (api.ctx_create)(&mut ctx, 0, dev))?;
            let mut state = Box::new(State { api, decoder: null_mut(), size: (0, 0), ready: None, error: None });
            let mut p = ParserParams {
                codec: HEVC, max_surfaces: 1, clock: 0, error_threshold: 100, max_display_delay: 0, flags: 0,
                reserved1: [0; 4], user: &mut *state as *mut State as Handle, sequence: Some(on_sequence),
                decode: Some(on_decode), display: Some(on_display), operating_point: null_mut(), sei: null_mut(),
                reserved2: [null_mut(); 5], ext: null_mut(),
            };
            let mut parser = null_mut();
            state.api.check("cuvidCreateVideoParser", (state.api.create_parser)(&mut parser, &mut p))?;
            Ok(Decoder { state, parser, resources: vec![] })
        }
    }

    /// Decodifica un frame completo. Devuelve el tamano si hay imagen lista para `copy_to`.
    pub fn decode(&mut self, data: &[u8]) -> Result<Option<(u32, u32)>, String> {
        // ENDOFPICTURE: no esperar al siguiente paquete para decodificar
        let mut p = Packet { flags: 0x08, size: data.len() as u32, payload: data.as_ptr(), timestamp: 0 };
        self.state.ready = None;
        let r = unsafe { (self.state.api.parse)(self.parser, &mut p) };
        if let Some(e) = self.state.error.take() { return Err(e); }
        self.state.api.check("cuvidParseVideoData", r)?;
        Ok(self.state.ready.map(|_| self.state.size))
    }

    /// Registra las texturas de destino: Y (R8) y UV (R8G8).
    pub fn set_targets(&mut self, tex: &[ID3D11Texture2D; 2]) -> Result<(), String> {
        self.clear_targets();
        for t in tex {
            let mut r = null_mut();
            self.state.api.check("cuGraphicsD3D11RegisterResource",
                unsafe { (self.state.api.register)(&mut r, t.as_raw(), 0) })?;
            self.resources.push(r);
        }
        Ok(())
    }
    pub fn clear_targets(&mut self) {
        for r in self.resources.drain(..) { unsafe { (self.state.api.unregister)(r); } }
    }

    /// Copia la imagen decodificada a las texturas, sin salir de la GPU.
    pub fn copy_to_targets(&mut self) -> Result<(), String> {
        let Some(d) = self.state.ready.take() else { return Ok(()) };
        let (w, h) = self.state.size;
        let api = &self.state.api;
        unsafe {
            let mut pp: ProcParams = std::mem::zeroed();
            pp.progressive = 1;
            pp.top_first = d.top_first;
            let (mut src, mut pitch) = (0u64, 0u32);
            api.check("cuvidMapVideoFrame", (api.map_frame)(self.state.decoder, d.index, &mut src, &mut pitch, &mut pp))?;
            let mut res = api.check("cuGraphicsMapResources", (api.map)(2, self.resources.as_mut_ptr(), null_mut()));
            if res.is_ok() {
                for (i, r) in self.resources.iter().enumerate() {
                    let mut array = null_mut();
                    res = res.and(api.check("cuGraphicsSubResourceGetMappedArray", (api.mapped_array)(&mut array, *r, 0, 0)));
                    if res.is_err() { break; }
                    let mut c: Memcpy2D = std::mem::zeroed();
                    c.src_type = 2; // memoria de GPU
                    c.src_device = src + if i == 1 { pitch as u64 * ((h + 1) & !1) as u64 } else { 0 };
                    c.src_pitch = pitch as usize;
                    c.dst_type = 3; // array
                    c.dst_array = array;
                    c.width_bytes = w as usize;
                    c.height = if i == 1 { h / 2 } else { h } as usize;
                    res = res.and(api.check("cuMemcpy2D", (api.memcpy2d)(&c)));
                }
                let u = api.check("cuGraphicsUnmapResources", (api.unmap)(2, self.resources.as_mut_ptr(), null_mut()));
                res = res.and(u);
            }
            (api.unmap_frame)(self.state.decoder, src);
            res
        }
    }
}
