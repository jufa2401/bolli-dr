//! The TV's own SDL2 and SDL2_ttf, loaded at run time (nothing of them is linked at build time, so the binary
//! builds anywhere and uses exactly the libraries the TV ships: SDL 2.0.10 with LG's Wayland backend).

use super::{Color, FRect, Rect, Vertex, api};
use libloading::Library;
use std::ffi::{c_char, c_int, c_void};

/// SDL_Event is a 56-byte union; the fields read here sit at fixed offsets. LG's SDL 2.0.10 has 4 more bytes before
/// the key state than stock SDL (measured on the CX: the scancode arrives at 20, not 16).
#[repr(C, align(8))]
pub struct Event(pub [u8; 56]);

impl Default for Event {
    fn default() -> Event {
        Event([0; 56])
    }
}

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

impl Sdl {
    /// LG's SDL 2.0.10 has no SDL_RenderGeometry (2.0.18): the caller draws its textured fallback
    pub fn geometry(&self, _ren: *mut c_void, _tex: *mut c_void, _verts: &[Vertex], _idx: &[c_int]) -> bool {
        false
    }

    /// A rectangle at sub-pixel coordinates: rounded to whole pixels here (as the SDL2 app always drew)
    pub fn fill_f(&self, ren: *mut c_void, r: &FRect) {
        let r = round_rect(r);
        unsafe { (self.fill_rect)(ren, &r) };
    }

    pub fn copy_f(&self, ren: *mut c_void, tex: *mut c_void, src: Option<&Rect>, dst: &FRect) {
        let d = round_rect(dst);
        unsafe { (self.copy)(ren, tex, src.map_or(std::ptr::null(), |r| r as *const Rect), &d) };
    }
}

fn round_rect(r: &FRect) -> Rect {
    Rect { x: r.x.round() as c_int, y: r.y.round() as c_int, w: r.w.round() as c_int, h: r.h.round() as c_int }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn surface_head_layout() {
        // pixels sits after flags, format pointer and three ints
        let p = std::mem::size_of::<*mut c_void>();
        assert_eq!(std::mem::offset_of!(SurfaceHead, pixels), if p == 4 { 20 } else { 32 });
    }
}
