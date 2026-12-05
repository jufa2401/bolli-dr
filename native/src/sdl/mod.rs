//! The SDL layer the UI draws through, one API over two backends:
//!
//! - default (`sdl2` feature, the shipped app): the TV's own SDL2 2.0.10 with LG's Wayland backend, SDL2_ttf and
//!   SDL2_image, loaded at run time (`sdl2.rs`; nothing of them is linked, so the binary builds anywhere and uses
//!   exactly the libraries the TV ships);
//! - `sdl3` feature: webosbrew's SDL3 for webOS linked in statically (`sdl3.rs`), with text drawn by fontdue
//!   (`text.rs`) and JPEG/PNG decoded in Rust (`decode.rs`). It fills the same tables (`Sdl`, `Ttf`, `Img`) with shims of
//!   the SDL2 signatures, so `ui/gfx.rs`, `ui/images.rs` and `app.rs` don't know which one they run on; what SDL3 adds
//!   (GPU geometry, float coordinates) is behind `Sdl::geometry`/`fill_f`/`copy_f`, which the SDL2 backend answers
//!   with "not here" or a rounded call, so its drawing stays as it was.
//!
//! Both: WebP artwork through the TV's libwebp (`WebP`), the remote's keys as LG's SDL2 scancodes (`misc/sdlkeys.rs`).

use libloading::Library;
use std::ffi::{CStr, CString, c_int, c_void};

#[cfg(not(feature = "sdl3"))]
mod sdl2;
#[cfg(not(feature = "sdl3"))]
pub use sdl2::*;

#[cfg(feature = "sdl3")]
mod decode;
#[cfg(any(test, feature = "sdl3"))]
mod events3;
#[cfg(feature = "sdl3")]
mod sdl3;
#[cfg(feature = "sdl3")]
mod text;
#[cfg(feature = "sdl3")]
pub use sdl3::*;

/// Which SDL this build draws with (for the log)
pub const BACKEND: &str = if cfg!(feature = "sdl3") { "SDL3 (linked, webosbrew 3.4.16-webos.6)" } else { "SDL2 (the TV's, dlopened)" };

pub const INIT_VIDEO: u32 = 0x20;
pub const INIT_EVENTS: u32 = 0x4000;
pub const WINDOW_FULLSCREEN: u32 = 0x1;
pub const RENDERER_ACCELERATED: u32 = 0x2;
pub const RENDERER_PRESENTVSYNC: u32 = 0x4;
pub const QUIT: u32 = 0x100;
pub const KEYDOWN: u32 = 0x300;
pub const KEYUP: u32 = 0x301;

#[repr(C)]
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Color {
    pub r: u8,
    pub g: u8,
    pub b: u8,
    pub a: u8,
}

/// SDL_Rect (the same in SDL2 and SDL3)
#[repr(C)]
#[derive(Clone, Copy, Default, Debug, PartialEq)]
pub struct Rect {
    pub x: c_int,
    pub y: c_int,
    pub w: c_int,
    pub h: c_int,
}

/// SDL_FRect: a rectangle at sub-pixel positions (smooth motion)
#[repr(C)]
#[derive(Clone, Copy, Default, Debug, PartialEq)]
pub struct FRect {
    pub x: f32,
    pub y: f32,
    pub w: f32,
    pub h: f32,
}

/// SDL3's SDL_Vertex: position, colour (0..1 floats), texture coordinate
#[repr(C)]
#[derive(Clone, Copy, Default, Debug, PartialEq)]
pub struct Vertex {
    pub pos: [f32; 2],
    pub color: [f32; 4],
    pub uv: [f32; 2],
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
#[cfg_attr(feature = "sdl3", allow(unused_imports))]
pub(crate) use api;

// The TV's libwebp (libwebp.so.7, the one its browser uses): WebP artwork decoded straight into a surface's pixels
api!(WebP {
    get_info: b"WebPGetInfo\0" => fn(*const u8, usize, *mut c_int, *mut c_int) -> c_int;
    decode_rgba_into: b"WebPDecodeRGBAInto\0" => fn(*const u8, usize, *mut u8, usize, c_int) -> *mut u8;
});

/// A WebP file: "RIFF" <size> "WEBP"
pub fn is_webp(data: &[u8]) -> bool {
    data.len() >= 12 && &data[0..4] == b"RIFF" && &data[8..12] == b"WEBP"
}

pub const IMG_INIT_JPG: c_int = 1;
pub const IMG_INIT_PNG: c_int = 2;
/// SDL_PIXELFORMAT_ABGR8888 (SDL2 and SDL3): bytes R, G, B, A in memory on little-endian ARM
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
    fn vertex_is_sdl3s_layout() {
        // SDL_FPoint position, SDL_FColor color, SDL_FPoint tex_coord
        assert_eq!(std::mem::size_of::<Vertex>(), 32);
        assert_eq!(std::mem::offset_of!(Vertex, color), 8);
        assert_eq!(std::mem::offset_of!(Vertex, uv), 24);
        assert_eq!(std::mem::size_of::<FRect>(), 16);
    }
}
