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
    /// SDL_KeyboardEvent.repeat
    pub fn repeat(&self) -> bool {
        self.0[17] != 0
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
    fill_rect: b"SDL_RenderFillRect\0" => fn(*mut c_void, *const Rect) -> c_int;
    copy: b"SDL_RenderCopy\0" => fn(*mut c_void, *mut c_void, *const Rect, *const Rect) -> c_int;
    present: b"SDL_RenderPresent\0" => fn(*mut c_void);
    create_texture_from_surface: b"SDL_CreateTextureFromSurface\0" => fn(*mut c_void, *mut c_void) -> *mut c_void;
    query_texture: b"SDL_QueryTexture\0" => fn(*mut c_void, *mut u32, *mut c_int, *mut c_int, *mut c_int) -> c_int;
    destroy_texture: b"SDL_DestroyTexture\0" => fn(*mut c_void);
    free_surface: b"SDL_FreeSurface\0" => fn(*mut c_void);
    poll_event: b"SDL_PollEvent\0" => fn(*mut Event) -> c_int;
    get_ticks: b"SDL_GetTicks\0" => fn() -> u32;
    // LG's SDL: a video window the media server draws into, under this app's (transparent) surface
    create_exported_window: b"SDL_webOSCreateExportedWindow\0" => fn(c_int) -> *const c_char;
    set_exported_window: b"SDL_webOSSetExportedWindow\0" => fn(*const c_char, *const Rect, *const Rect) -> c_int;
});

api!(Ttf {
    init: b"TTF_Init\0" => fn() -> c_int;
    open_font: b"TTF_OpenFont\0" => fn(*const c_char, c_int) -> *mut c_void;
    render_utf8_blended: b"TTF_RenderUTF8_Blended\0" => fn(*mut c_void, *const c_char, Color) -> *mut c_void;
});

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

    pub fn draw(&self, sdl: &Sdl, ren: *mut c_void, x: c_int, y: c_int) {
        let r = Rect { x, y, w: self.w, h: self.h };
        unsafe {
            (sdl.copy)(ren, self.tex, std::ptr::null(), &r);
        }
    }

    pub fn free(self, sdl: &Sdl) {
        unsafe { (sdl.destroy_texture)(self.tex) }
    }
}
