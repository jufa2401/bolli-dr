//! The TV's own SDL2 and SDL2_ttf, loaded at run time (nothing of them is linked at build time, so the binary
//! builds anywhere and uses exactly the libraries the TV ships: SDL 2.0.10 with LG's Wayland backend).

use libloading::Library;
use std::ffi::{CStr, CString, c_char, c_int, c_void};

pub const INIT_VIDEO: u32 = 0x20;
pub const INIT_EVENTS: u32 = 0x4000;
pub const WINDOW_FULLSCREEN: u32 = 0x1;
pub const RENDERER_ACCELERATED: u32 = 0x2;
pub const RENDERER_PRESENTVSYNC: u32 = 0x4;
pub const QUIT: u32 = 0x100;
pub const KEYDOWN: u32 = 0x300;
pub const KEYUP: u32 = 0x301;

#[repr(C)]
#[derive(Clone, Copy)]
pub struct Color {
    pub r: u8,
    pub g: u8,
    pub b: u8,
    pub a: u8,
}

#[repr(C)]
#[derive(Clone, Copy, Default)]
pub struct Rect {
    pub x: c_int,
    pub y: c_int,
    pub w: c_int,
    pub h: c_int,
}

/// SDL_Event is a 56-byte union; the fields read here sit at fixed offsets. LG's SDL 2.0.10 has 4 more bytes before
/// the key state than stock SDL (measured on the CX: the scancode arrives at 20, not 16).
#[repr(C, align(8))]
pub struct Event(pub [u8; 56]);

impl Event {
    pub fn kind(&self) -> u32 {
        u32::from_ne_bytes(self.0[0..4].try_into().unwrap())
    }
    /// SDL_KeyboardEvent.keysym.scancode (CX: Up 82, Down 81, Left 80, Right 79, OK 40, Red 486, Green 487)
    pub fn scancode(&self) -> i32 {
        i32::from_ne_bytes(self.0[20..24].try_into().unwrap())
    }
    /// SDL_KeyboardEvent.keysym.sym
    pub fn keycode(&self) -> i32 {
        i32::from_ne_bytes(self.0[24..28].try_into().unwrap())
    }
    /// The auto-repeat flag: bit 0x100 of the state word at +16 (low byte: pressed 1 / released 0; measured by
    /// plx-native on LG's SDL, `docs/remote-keys.md` §1)
    pub fn repeat(&self) -> bool {
        self.0[17] & 1 != 0
    }
    /// SDL_WindowEvent.event (the sub-event of an SDL_WINDOWEVENT; at +12 as in stock SDL, which is not verified on
    /// LG's fork: a shifted layout reads 0 here, which is no event)
    pub fn window_event(&self) -> u8 {
        self.0[12]
    }
}

macro_rules! api {
    ($name:ident { $($field:ident : $sym:literal => fn($($arg:ty),*) $(-> $ret:ty)?;)* }) => {
        pub struct $name {
            _lib: Library,
            $(pub $field: unsafe extern "C" fn($($arg),*) $(-> $ret)?,)*
        }
        impl $name {
            pub fn load(path: &str) -> Result<Self, String> {
                unsafe {
                    let lib = Library::new(path).map_err(|e| format!("{path}: {e}"))?;
                    $(let $field = *lib.get::<unsafe extern "C" fn($($arg),*) $(-> $ret)?>($sym)
                        .map_err(|e| format!("{path}: {e}"))?;)*
                    Ok(Self { _lib: lib, $($field,)* })
                }
            }
        }
    };
}

api!(Sdl {
    init: b"SDL_Init\0" => fn(u32) -> c_int;
    quit: b"SDL_Quit\0" => fn();
    get_error: b"SDL_GetError\0" => fn() -> *const c_char;
    set_hint: b"SDL_SetHint\0" => fn(*const c_char, *const c_char) -> c_int;
    create_window: b"SDL_CreateWindow\0" => fn(*const c_char, c_int, c_int, c_int, c_int, u32) -> *mut c_void;
    destroy_window: b"SDL_DestroyWindow\0" => fn(*mut c_void);
    create_renderer: b"SDL_CreateRenderer\0" => fn(*mut c_void, c_int, u32) -> *mut c_void;
    destroy_renderer: b"SDL_DestroyRenderer\0" => fn(*mut c_void);
    get_renderer_output_size: b"SDL_GetRendererOutputSize\0" => fn(*mut c_void, *mut c_int, *mut c_int) -> c_int;
    set_draw_color: b"SDL_SetRenderDrawColor\0" => fn(*mut c_void, u8, u8, u8, u8) -> c_int;
    set_draw_blend_mode: b"SDL_SetRenderDrawBlendMode\0" => fn(*mut c_void, c_int) -> c_int;
    clear: b"SDL_RenderClear\0" => fn(*mut c_void) -> c_int;
    set_clip_rect: b"SDL_RenderSetClipRect\0" => fn(*mut c_void, *const Rect) -> c_int;
    fill_rect: b"SDL_RenderFillRect\0" => fn(*mut c_void, *const Rect) -> c_int;
    copy: b"SDL_RenderCopy\0" => fn(*mut c_void, *mut c_void, *const Rect, *const Rect) -> c_int;
    present: b"SDL_RenderPresent\0" => fn(*mut c_void);
    create_texture_from_surface: b"SDL_CreateTextureFromSurface\0" => fn(*mut c_void, *mut c_void) -> *mut c_void;
    query_texture: b"SDL_QueryTexture\0" => fn(*mut c_void, *mut u32, *mut c_int, *mut c_int, *mut c_int) -> c_int;
    destroy_texture: b"SDL_DestroyTexture\0" => fn(*mut c_void);
    free_surface: b"SDL_FreeSurface\0" => fn(*mut c_void);
    poll_event: b"SDL_PollEvent\0" => fn(*mut Event) -> c_int;
    wait_event_timeout: b"SDL_WaitEventTimeout\0" => fn(*mut Event, c_int) -> c_int;
    create_texture: b"SDL_CreateTexture\0" => fn(*mut c_void, u32, c_int, c_int, c_int) -> *mut c_void;
    update_texture: b"SDL_UpdateTexture\0" => fn(*mut c_void, *const Rect, *const c_void, c_int) -> c_int;
    set_texture_blend_mode: b"SDL_SetTextureBlendMode\0" => fn(*mut c_void, c_int) -> c_int;
    set_texture_alpha_mod: b"SDL_SetTextureAlphaMod\0" => fn(*mut c_void, u8) -> c_int;
    set_texture_color_mod: b"SDL_SetTextureColorMod\0" => fn(*mut c_void, u8, u8, u8) -> c_int;
    rw_from_const_mem: b"SDL_RWFromConstMem\0" => fn(*const c_void, c_int) -> *mut c_void;
    create_rgb_surface_with_format: b"SDL_CreateRGBSurfaceWithFormat\0" => fn(u32, c_int, c_int, c_int, u32) -> *mut c_void;
    get_ticks: b"SDL_GetTicks\0" => fn() -> u32;
    // LG's SDL: a video window the media server draws into, under this app's (transparent) surface
    create_exported_window: b"SDL_webOSCreateExportedWindow\0" => fn(c_int) -> *const c_char;
    set_exported_window: b"SDL_webOSSetExportedWindow\0" => fn(*const c_char, *const Rect, *const Rect) -> c_int;
});

api!(Ttf {
    init: b"TTF_Init\0" => fn() -> c_int;
    open_font: b"TTF_OpenFont\0" => fn(*const c_char, c_int) -> *mut c_void;
    render_utf8_blended: b"TTF_RenderUTF8_Blended\0" => fn(*mut c_void, *const c_char, Color) -> *mut c_void;
    font_height: b"TTF_FontHeight\0" => fn(*mut c_void) -> c_int;
    size_utf8: b"TTF_SizeUTF8\0" => fn(*mut c_void, *const c_char, *mut c_int, *mut c_int) -> c_int;
});

// The TV's SDL2_image (2.0.1): JPEG and PNG decoding into an SDL_Surface off the UI thread (ui/images.rs). It is
// built without WebP (links libjpeg, libpng, libtiff only); WebP goes through the TV's libwebp below instead
api!(Img {
    init: b"IMG_Init\0" => fn(c_int) -> c_int;
    load_rw: b"IMG_Load_RW\0" => fn(*mut c_void, c_int) -> *mut c_void;
});

// The TV's libwebp (libwebp.so.7, the one its browser uses): WebP artwork decoded straight into a surface's pixels
api!(WebP {
    get_info: b"WebPGetInfo\0" => fn(*const u8, usize, *mut c_int, *mut c_int) -> c_int;
    decode_rgba_into: b"WebPDecodeRGBAInto\0" => fn(*const u8, usize, *mut u8, usize, c_int) -> *mut u8;
});

/// The start of SDL_Surface (stable across SDL 2.0.x): enough to reach the pixels
#[repr(C)]
pub struct SurfaceHead {
    pub flags: u32,
    pub format: *mut c_void,
    pub w: c_int,
    pub h: c_int,
    pub pitch: c_int,
    pub pixels: *mut c_void,
}

/// A WebP file: "RIFF" <size> "WEBP"
pub fn is_webp(data: &[u8]) -> bool {
    data.len() >= 12 && &data[0..4] == b"RIFF" && &data[8..12] == b"WEBP"
}

pub const IMG_INIT_JPG: c_int = 1;
pub const IMG_INIT_PNG: c_int = 2;
/// SDL_PIXELFORMAT_ABGR8888: bytes R, G, B, A in memory on little-endian ARM
pub const PIXELFORMAT_RGBA32: u32 = 0x1676_2004;
pub const TEXTUREACCESS_STATIC: c_int = 0;
pub const BLENDMODE_NONE: c_int = 0;
pub const BLENDMODE_BLEND: c_int = 1;

impl Sdl {
    pub fn error(&self) -> String {
        unsafe { CStr::from_ptr((self.get_error)()).to_string_lossy().into_owned() }
    }

    pub fn hint(&self, name: &str, value: &str) {
        let (n, v) = (CString::new(name).unwrap(), CString::new(value).unwrap());
        unsafe {
            (self.set_hint)(n.as_ptr(), v.as_ptr());
        }
    }
}

/// A line of text drawn once into a texture
pub struct Text {
    pub tex: *mut c_void,
    pub w: c_int,
    pub h: c_int,
}

impl Text {
    pub fn new(sdl: &Sdl, ttf: &Ttf, ren: *mut c_void, font: *mut c_void, s: &str, color: Color) -> Option<Text> {
        let c = CString::new(s).ok()?;
        unsafe {
            let surf = (ttf.render_utf8_blended)(font, c.as_ptr(), color);
            if surf.is_null() {
                return None;
            }
            let tex = (sdl.create_texture_from_surface)(ren, surf);
            (sdl.free_surface)(surf);
            if tex.is_null() {
                return None;
            }
            let (mut w, mut h) = (0, 0);
            (sdl.query_texture)(tex, std::ptr::null_mut(), std::ptr::null_mut(), &mut w, &mut h);
            Some(Text { tex, w, h })
        }
    }
}

#[cfg(test)]
mod webp_tests {
    use super::*;

    #[test]
    fn webp_magic() {
        assert!(is_webp(b"RIFF\x10\0\0\0WEBPVP8 "));
        assert!(!is_webp(b"\xff\xd8\xff\xe0\0\x10JFIF\0\x01"));
        assert!(!is_webp(b"RIFF"));
    }

    #[test]
    fn surface_head_layout() {
        // pixels sits after flags, format pointer and three ints
        let p = std::mem::size_of::<*mut c_void>();
        assert_eq!(std::mem::offset_of!(SurfaceHead, pixels), if p == 4 { 20 } else { 32 });
    }
}
