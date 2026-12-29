//! Rendering: Direct2D on the GPU, presented through DirectComposition, with
//! a software fallback that pushes a DIB with `UpdateLayeredWindowIndirect`.
//!
//! The island window is a fixed-size, per-pixel-alpha layered window that is
//! big enough for the largest island (the widest, tallest expanded page plus
//! spring overshoot). The island is drawn centred in it, so nothing moves or
//! resizes while it morphs: its centre stays on one pixel and its edges glide
//! at sub-pixel precision.
//!
//! GPU renderer (any Direct3D 11 device, WARP included; the device itself is
//! in `gpu.rs`, one for every notch): frames go to a
//! premultiplied-alpha flip-model swap chain that DWM composes on the vblank,
//! with no CPU copies. DWM shows them in a window of their own that takes
//! no input (`window::create_visual_window`); the layered island window's
//! own bitmap then only carries an invisible hit-test mask (alpha 1/255
//! where the island takes the mouse, pen and touch, 0 elsewhere), so
//! transparent pixels stay click-through and tap-through as before.
//!
//! Software renderer (no Direct3D or DirectComposition, e.g. under Wine, or
//! after repeated device loss): the frame itself is the window's bitmap, and
//! each frame only copies the rectangle the island covers.
//!
//! All drawing coordinates are DIPs; the render target's DPI is set to the
//! monitor DPI so Direct2D does the scaling. Frames are only produced while
//! something animates, so idle CPU stays at zero.
// Lo que aún no se usa lo usarán los planes siguientes (Música, Shelf, ajustes).

use crate::glass::{GlassParams, GlassPass};
use crate::gpu::{Device, GpuShared, IconGeometry, Kit};
use crate::icons::{self, Icon};
use notchi_core::capture::{By, Capture};
use notchi_core::geom::{Color, Point, Rect};
use notchi_core::gpu_share::{Handover, SurfaceTries};
use notchi_core::look::{self, Look};
use notchi_core::skin::Accents;
use notchi_core::svgpath::Seg;
use std::collections::HashMap;
use std::ffi::c_void;
use std::mem::ManuallyDrop;
use std::rc::Rc;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::Arc;
use windows::core::{Interface, Result};
use windows::Foundation::Numerics::Matrix3x2;
use windows::Win32::Foundation::{BOOL, COLORREF, E_NOTIMPL, HWND, POINT, RECT, SIZE};
use windows::Win32::Graphics::Direct2D::Common::*;
use windows::Win32::Graphics::Direct2D::*;
use windows::Win32::Graphics::DirectComposition::{IDCompositionTarget, IDCompositionVisual};
use windows::Win32::Graphics::DirectWrite::*;
use windows::Win32::Graphics::Dxgi::Common::*;
use windows::Win32::Graphics::Dxgi::*;
use windows::Win32::Graphics::Gdi::*;
use windows::Win32::UI::WindowsAndMessaging::{
    DestroyWindow, ShowWindow, UpdateLayeredWindowIndirect, SW_HIDE, SW_SHOWNOACTIVATE, ULW_ALPHA, UPDATELAYEREDWINDOWINFO,
};

// ---------------------------------------------------------------- images

/// Decoded image: premultiplied BGRA, top-down rows, `width * 4` stride.
pub struct ImageData {
    pub id: u64,
    pub width: u32,
    pub height: u32,
    pub pixels: Vec<u8>,
    secondary: std::sync::OnceLock<Color>,
}

impl std::fmt::Debug for ImageData {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "ImageData#{}({}x{})", self.id, self.width, self.height)
    }
}

pub type Image = Arc<ImageData>;

static NEXT_IMAGE_ID: AtomicU64 = AtomicU64::new(1);

impl ImageData {
    pub fn new(width: u32, height: u32, pixels: Vec<u8>) -> Image {
        debug_assert_eq!(pixels.len(), (width * height * 4) as usize);
        Arc::new(ImageData {
            secondary: Default::default(),
            id: NEXT_IMAGE_ID.fetch_add(1, Ordering::Relaxed),
            width,
            height,
            pixels,
        })
    }

    /// Sample at most 512 pixels once per cover. Prefer a recurring contrasting
    /// colour over isolated pixels from text or compression noise.
    pub fn gradient_end(&self, base: Color) -> Color {
        *self.secondary.get_or_init(|| {
            let mut bins = [(0u32, 0f32, 0f32, 0f32); 64];
            let step = (self.pixels.len() / 4).div_ceil(512).max(1);
            for p in self.pixels.chunks_exact(4).step_by(step) {
                if p[3] < 128 {
                    continue;
                }
                let channel = |i: usize| (p[i] as f32 / p[3] as f32).min(1.);
                let (r, g, b) = (channel(2), channel(1), channel(0));
                let key = |v: f32| (v * 3.99) as usize;
                let bin = &mut bins[key(r) * 16 + key(g) * 4 + key(b)];
                bin.0 += 1;
                bin.1 += r;
                bin.2 += g;
                bin.3 += b;
            }
            let mut best = 0.02;
            let mut end = Color::lerp(
                base,
                if base.luminance() < 0.6 {
                    Color::white(1.)
                } else {
                    Color::black(1.)
                },
                0.42,
            );
            for (count, r, g, b) in bins {
                if count == 0 {
                    continue;
                }
                let n = count as f32;
                let c = Color::rgba(r / n, g / n, b / n, 1.).for_island_accent();
                let distance = (c.r - base.r).powi(2) + (c.g - base.g).powi(2) + (c.b - base.b).powi(2);
                let chroma = c.r.max(c.g).max(c.b) - c.r.min(c.g).min(c.b);
                let score = distance * (0.15 + chroma) * n.sqrt();
                if distance > 0.04 && score > best {
                    best = score;
                    end = c;
                }
            }
            end
        })
    }

    /// A saturated, reasonably bright colour from the image (for accents),
    /// falling back to the plain average for greyscale art.
    pub fn accent_color(&self) -> Color {
        let (mut best, mut best_score) = (None, 0.0f32);
        let (mut sr, mut sg, mut sb, mut n) = (0.0f32, 0.0f32, 0.0f32, 0.0f32);
        let px = (self.width * self.height) as usize;
        let step = (px / 2048).max(1);
        let mut i = 0;
        while i < px {
            let o = i * 4;
            let a = self.pixels[o + 3] as f32 / 255.0;
            if a > 0.5 {
                let b = self.pixels[o] as f32 / 255.0 / a;
                let g = self.pixels[o + 1] as f32 / 255.0 / a;
                let r = self.pixels[o + 2] as f32 / 255.0 / a;
                sr += r;
                sg += g;
                sb += b;
                n += 1.0;
                let max = r.max(g).max(b);
                let min = r.min(g).min(b);
                let sat = if max > 0.0 { (max - min) / max } else { 0.0 };
                // Prefer vivid AND bright pixels (the old score picked dark seas).
                let score = sat * max * max;
                if score > best_score {
                    best_score = score;
                    best = Some(Color::rgba(r.min(1.0), g.min(1.0), b.min(1.0), 1.0));
                }
            }
            i += step;
        }
        match best {
            Some(c) if best_score > 0.2 => c.for_island_accent(),
            _ if n > 0.0 => Color::rgba(sr / n, sg / n, sb / n, 1.0).for_island_accent(),
            _ => Color::hex(0x0A84FF),
        }
    }
}

#[cfg(test)]
#[test]
fn artwork_gradient_uses_two_colors_and_handles_flat_covers() {
    let art = ImageData::new(3, 1, vec![0, 255, 0, 255, 255, 0, 0, 255, 0, 0, 0, 0]);
    let base = art.accent_color();
    let end = art.gradient_end(base);
    assert!(base.g > 0.9 && end.b > 0.9 && end.g < 0.4);
    assert_eq!(art.gradient_end(base), end);
    let mono = ImageData::new(1, 1, vec![50, 50, 50, 255]);
    assert_ne!(mono.gradient_end(mono.accent_color()), mono.accent_color());
}

// ---------------------------------------------------------------- text

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Weight {
    Regular,
    Semibold,
    Bold,
}

impl Weight {
    fn dwrite(self) -> DWRITE_FONT_WEIGHT {
        match self {
            Weight::Regular => DWRITE_FONT_WEIGHT_NORMAL,
            Weight::Semibold => DWRITE_FONT_WEIGHT_SEMI_BOLD,
            Weight::Bold => DWRITE_FONT_WEIGHT_BOLD,
        }
    }
}

/// Where a text sits in its box: the start is the left side, or the right one
/// on a page drawn mirrored ([`Canvas::turn`]).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Align {
    Start,
    Center,
    End,
}

impl Align {
    fn swapped(self) -> Align {
        match self {
            Align::Start => Align::End,
            Align::Center => Align::Center,
            Align::End => Align::Start,
        }
    }
}

/// The type scale. Use these instead of literal sizes; nothing below CAPTION.
pub mod ts {
    pub const CAPTION: f32 = 11.0;
    pub const FOOTNOTE: f32 = 12.0;
    pub const BODY: f32 = 13.0;
    pub const HEADLINE: f32 = 15.0;
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct TextStyle {
    pub size: f32,
    pub weight: Weight,
    pub color: Color,
    pub align: Align,
    /// Fixed-width digits (timers, clocks) so numbers don't jiggle.
    pub tabular: bool,
    /// Wrap onto several lines instead of a single ellipsized line.
    pub wrap: bool,
    /// Vertically centre inside the rect (default) or top-align.
    pub vcenter: bool,
    /// Uniform line height as a multiple of the size (0 = font default).
    pub line: f32,
    /// The text is the user's or Windows' (a song title, a file name), not a
    /// label of ours: it ends in "…" if it does not fit, and never shrinks
    /// (D201).
    pub user: bool,
}

impl TextStyle {
    pub fn new(size: f32) -> Self {
        Self {
            size,
            weight: Weight::Regular,
            color: notchi_core::geom::palette::TEXT,
            align: Align::Start,
            tabular: false,
            wrap: false,
            vcenter: true,
            line: 0.0,
            user: false,
        }
    }
    pub fn caption() -> Self {
        Self::new(ts::CAPTION)
    }
    pub fn footnote() -> Self {
        Self::new(ts::FOOTNOTE)
    }
    pub fn body() -> Self {
        Self::new(ts::BODY)
    }
    pub fn headline() -> Self {
        Self::new(ts::HEADLINE).weight(Weight::Semibold)
    }
    /// Uniform line spacing (e.g. 1.2) so wrapped lines read as one unit.
    pub fn line_spacing(mut self, mult: f32) -> Self {
        self.line = mult;
        self
    }
    pub fn weight(mut self, w: Weight) -> Self {
        self.weight = w;
        self
    }
    pub fn color(mut self, c: Color) -> Self {
        self.color = c;
        self
    }
    pub fn align(mut self, a: Align) -> Self {
        self.align = a;
        self
    }
    pub fn center(self) -> Self {
        self.align(Align::Center)
    }
    pub fn end(self) -> Self {
        self.align(Align::End)
    }
    pub fn tabular(mut self) -> Self {
        self.tabular = true;
        self
    }
    pub fn wrap(mut self) -> Self {
        self.wrap = true;
        self
    }
    pub fn top(mut self) -> Self {
        self.vcenter = false;
        self
    }
    /// The user's text, see [`TextStyle::user`].
    pub fn user(self) -> Self {
        self.user_if(true)
    }
    pub fn user_if(mut self, user: bool) -> Self {
        self.user = user;
        self
    }
}

fn wide(s: &str) -> Vec<u16> {
    s.encode_utf16().collect()
}

fn d2d_color(c: Color) -> D2D1_COLOR_F {
    D2D1_COLOR_F {
        r: c.r,
        g: c.g,
        b: c.b,
        a: c.a.clamp(0.0, 1.0),
    }
}

fn rectf(r: Rect) -> D2D_RECT_F {
    D2D_RECT_F {
        left: r.x,
        top: r.y,
        right: r.x + r.w,
        bottom: r.y + r.h,
    }
}

fn pt(x: f32, y: f32) -> D2D_POINT_2F {
    D2D_POINT_2F { x, y }
}

// ---------------------------------------------------------------- targets

/// Direct2D (software) into a top-down 32-bit premultiplied DIB that is
/// pushed to the layered window with `UpdateLayeredWindowIndirect`.
struct SoftTarget {
    rt: ID2D1DCRenderTarget,
    mem_dc: HDC,
    dib: HBITMAP,
    old_bmp: HGDIOBJ,
    bits: *mut u8,
    cap_w: i32,
    cap_h: i32,
    /// Position and size last given to the window: (x, y, w, h).
    shown: Option<(i32, i32, i32, i32)>,
    /// El tamaño con el que está enlazado el DIB a Direct2D. `BindDC` rehace
    /// la superficie intermedia y la vuelve a copiar entera: por frame, era
    /// en torno al 45 % de lo que cuesta pintar el ecualizador (D240).
    bound: Option<(i32, i32)>,
    /// Cuántas veces se enlazó el DIB (solo en los tests, D240).
    #[cfg(test)]
    binds: u32,
}

impl Drop for SoftTarget {
    fn drop(&mut self) {
        unsafe {
            SelectObject(self.mem_dc, self.old_bmp);
            let _ = DeleteObject(self.dib);
            let _ = DeleteDC(self.mem_dc);
        }
    }
}

impl SoftTarget {
    fn new(d2d: &ID2D1Factory) -> Result<Self> {
        unsafe {
            let props = D2D1_RENDER_TARGET_PROPERTIES {
                r#type: D2D1_RENDER_TARGET_TYPE_SOFTWARE,
                pixelFormat: PREMUL_BGRA,
                dpiX: 0.0,
                dpiY: 0.0,
                usage: D2D1_RENDER_TARGET_USAGE_NONE,
                minLevel: D2D1_FEATURE_LEVEL_DEFAULT,
            };
            let rt = d2d.CreateDCRenderTarget(&props)?;
            rt.SetTextAntialiasMode(D2D1_TEXT_ANTIALIAS_MODE_GRAYSCALE);
            rt.SetAntialiasMode(D2D1_ANTIALIAS_MODE_PER_PRIMITIVE);
            let mem_dc = CreateCompatibleDC(None);
            let mut t = SoftTarget {
                rt,
                mem_dc,
                dib: HBITMAP::default(),
                old_bmp: HGDIOBJ::default(),
                bits: std::ptr::null_mut(),
                cap_w: 0,
                cap_h: 0,
                shown: None,
                bound: None,
                #[cfg(test)]
                binds: 0,
            };
            t.ensure_capacity(512, 128)?;
            Ok(t)
        }
    }

    /// Make sure the DIB can hold a `w`×`h` pixel frame.
    fn ensure_capacity(&mut self, w: i32, h: i32) -> Result<()> {
        if w <= self.cap_w && h <= self.cap_h && !self.bits.is_null() {
            return Ok(());
        }
        let (nw, nh) = dib_capacity(w.max(self.cap_w), h.max(self.cap_h));
        self.alloc(nw, nh)
    }

    /// El DIB justo para un frame de `w`×`h` (redondeado a 64): crece y
    /// también encoge, para que la ventana del planificador no deje memoria
    /// atrás al cerrarse (D62).
    fn fit_capacity(&mut self, w: i32, h: i32) -> Result<()> {
        let (nw, nh) = dib_capacity(w, h);
        if (nw, nh) == (self.cap_w, self.cap_h) && !self.bits.is_null() {
            return Ok(());
        }
        self.alloc(nw, nh)
    }

    /// Un DIB nuevo de `nw`×`nh` en lugar del de ahora.
    fn alloc(&mut self, nw: i32, nh: i32) -> Result<()> {
        unsafe {
            let bmi = BITMAPINFO {
                bmiHeader: BITMAPINFOHEADER {
                    biSize: std::mem::size_of::<BITMAPINFOHEADER>() as u32,
                    biWidth: nw,
                    biHeight: -nh, // top-down
                    biPlanes: 1,
                    biBitCount: 32,
                    biCompression: BI_RGB.0,
                    ..Default::default()
                },
                ..Default::default()
            };
            let mut bits: *mut c_void = std::ptr::null_mut();
            let dib = CreateDIBSection(self.mem_dc, &bmi, DIB_RGB_COLORS, &mut bits, None, 0)?;
            let prev = SelectObject(self.mem_dc, dib);
            if self.dib.is_invalid() {
                self.old_bmp = prev;
            } else {
                let _ = DeleteObject(self.dib);
            }
            self.dib = dib;
            self.bits = bits as *mut u8;
            self.cap_w = nw;
            self.cap_h = nh;
            // A fresh DIB is zeroed (transparent); the window must get all of it.
            self.shown = None;
            self.bound = None;
        }
        Ok(())
    }

    unsafe fn begin(&mut self, w: i32, h: i32, dpi: f32) -> Result<()> {
        if self.bound != Some((w, h)) {
            let rc = RECT {
                left: 0,
                top: 0,
                right: w,
                bottom: h,
            };
            self.rt.BindDC(self.mem_dc, &rc)?;
            self.bound = Some((w, h));
            #[cfg(test)]
            {
                self.binds += 1;
            }
        }
        self.rt.SetDpi(dpi, dpi);
        self.rt.BeginDraw();
        Ok(())
    }

    /// Push the DIB to the window at (`x`, `y`), size `w`×`h`. With `dirty`,
    /// only that rectangle is copied (unless the window moved or resized).
    unsafe fn push(&mut self, hwnd: HWND, x: i32, y: i32, w: i32, h: i32, dirty: Option<RECT>) -> Result<()> {
        let same = self.shown == Some((x, y, w, h));
        let dirty = dirty.filter(|_| same).map(|d| RECT {
            left: d.left.clamp(0, w),
            top: d.top.clamp(0, h),
            right: d.right.clamp(0, w),
            bottom: d.bottom.clamp(0, h),
        });
        if dirty.is_some_and(|d| d.right <= d.left || d.bottom <= d.top) {
            return Ok(());
        }
        let blend = BLENDFUNCTION {
            BlendOp: AC_SRC_OVER as u8,
            BlendFlags: 0,
            SourceConstantAlpha: 255,
            AlphaFormat: AC_SRC_ALPHA as u8,
        };
        let (dst, size, src) = (POINT { x, y }, SIZE { cx: w, cy: h }, POINT { x: 0, y: 0 });
        let info = UPDATELAYEREDWINDOWINFO {
            cbSize: std::mem::size_of::<UPDATELAYEREDWINDOWINFO>() as u32,
            hdcDst: HDC::default(),
            pptDst: &dst,
            psize: &size,
            hdcSrc: self.mem_dc,
            pptSrc: &src,
            crKey: COLORREF(0),
            pblend: &blend,
            dwFlags: ULW_ALPHA,
            prcDirty: dirty.as_ref().map_or(std::ptr::null(), |d| d as *const RECT),
        };
        if UpdateLayeredWindowIndirect(hwnd, &info).as_bool() {
            self.shown = Some((x, y, w, h));
            Ok(())
        } else {
            self.shown = None;
            Err(windows::core::Error::from_win32())
        }
    }

    /// Dónde hay algo en los primeros `w`×`h` píxeles del DIB; sin nada, el
    /// primero.
    fn painted(&self, w: i32, h: i32) -> RECT {
        let (w, h) = (w.min(self.cap_w), h.min(self.cap_h));
        let mut r = RECT::default();
        for y in 0..h {
            // SAFETY: la fila y su ancho caben en el DIB, de `cap_w`×`cap_h`.
            let row = unsafe { std::slice::from_raw_parts((self.bits as *const u32).add((y * self.cap_w) as usize), w as usize) };
            let Some(a) = row.iter().position(|p| *p != 0) else { continue };
            let b = row.iter().rposition(|p| *p != 0).unwrap_or(a);
            r = px_union(
                r,
                RECT {
                    left: a as i32,
                    top: y,
                    right: b as i32 + 1,
                    bottom: y + 1,
                },
            );
        }
        r.right = r.right.max(r.left + 1);
        r.bottom = r.bottom.max(r.top + 1);
        r
    }

    /// Pone a cero los primeros `w`×`h` píxeles del DIB, que los tiene.
    /// Direct2D no se entera: el próximo frame vuelve a enlazar.
    fn wipe(&mut self, w: i32, h: i32) {
        self.bound = None;
        let (w, h) = (w.min(self.cap_w), h.min(self.cap_h));
        for row in 0..h {
            // SAFETY: la fila y su ancho caben en el DIB, de `cap_w`×`cap_h`.
            unsafe { std::ptr::write_bytes(self.bits.add((row * self.cap_w * 4) as usize), 0, (w * 4) as usize) };
        }
    }

    /// Give `hwnd`, another layered window, a fully transparent `w`×`h`
    /// bitmap at (`x`, `y`): it places and sizes that window and shows
    /// nothing of its own. Clears the DIB on the way; what the island's
    /// window shows stays, and its next push redraws what it copies.
    unsafe fn push_clear(&mut self, hwnd: HWND, x: i32, y: i32, w: i32, h: i32) -> Result<()> {
        self.ensure_capacity(w, h)?;
        self.wipe(w, h);
        let blend = BLENDFUNCTION {
            BlendOp: AC_SRC_OVER as u8,
            BlendFlags: 0,
            SourceConstantAlpha: 255,
            AlphaFormat: AC_SRC_ALPHA as u8,
        };
        let (dst, size, src) = (POINT { x, y }, SIZE { cx: w, cy: h }, POINT { x: 0, y: 0 });
        let info = UPDATELAYEREDWINDOWINFO {
            cbSize: std::mem::size_of::<UPDATELAYEREDWINDOWINFO>() as u32,
            hdcDst: HDC::default(),
            pptDst: &dst,
            psize: &size,
            hdcSrc: self.mem_dc,
            pptSrc: &src,
            crKey: COLORREF(0),
            pblend: &blend,
            dwFlags: ULW_ALPHA,
            prcDirty: std::ptr::null(),
        };
        if UpdateLayeredWindowIndirect(hwnd, &info).as_bool() {
            Ok(())
        } else {
            Err(windows::core::Error::from_win32())
        }
    }
}

/// What a notch has of its own on the shared [`Device`]: a Direct2D context
/// that draws into a flip-model swap chain, which DirectComposition shows on
/// the island window.
struct GpuTarget {
    // Declaration order is drop order: the composition target goes first, so
    // the window falls back to its own bitmap before the device goes away.
    target: IDCompositionTarget,
    visual: IDCompositionVisual,
    /// Lo que presenta se ve ([`GpuTarget::reveal`]).
    revealed: bool,
    /// The bitmap over the back buffer and its DPI (O14).
    target_bmp: Option<(ID2D1Bitmap1, f32)>,
    dc: ID2D1DeviceContext,
    swap: IDXGISwapChain1,
    dev: Rc<Device>,
}

impl Drop for GpuTarget {
    fn drop(&mut self) {
        // El dispositivo puede seguir con otro notch: la ventana deja de
        // enseñar su último frame ahora, y no cuando se suelte.
        unsafe {
            let _ = self.target.SetRoot(None::<&IDCompositionVisual>);
            let _ = self.dev.dcomp.Commit();
        }
    }
}

impl GpuTarget {
    unsafe fn new(dev: Rc<Device>, hwnd: HWND, w: i32, h: i32) -> Result<Self> {
        let dc = dev.d2d.CreateDeviceContext(D2D1_DEVICE_CONTEXT_OPTIONS_NONE)?;
        let desc = DXGI_SWAP_CHAIN_DESC1 {
            Width: w as u32,
            Height: h as u32,
            Format: DXGI_FORMAT_B8G8R8A8_UNORM,
            Stereo: BOOL(0),
            SampleDesc: DXGI_SAMPLE_DESC { Count: 1, Quality: 0 },
            BufferUsage: DXGI_USAGE_RENDER_TARGET_OUTPUT,
            // Three: drawing the next frame never waits for DWM to let go of one.
            BufferCount: 3,
            Scaling: DXGI_SCALING_STRETCH,
            SwapEffect: DXGI_SWAP_EFFECT_FLIP_SEQUENTIAL,
            AlphaMode: DXGI_ALPHA_MODE_PREMULTIPLIED,
            Flags: 0,
        };
        let swap = dev.dxgi.CreateSwapChainForComposition(&dev.d3d, &desc, None)?;
        let target = dev.dcomp.CreateTargetForHwnd(hwnd, true)?;
        let visual = dev.dcomp.CreateVisual()?;
        visual.SetContent(&swap)?;
        // Fuera de la ventana hasta que toque (D529): Windows sigue tomando lo
        // que se presenta, y no se ve.
        visual.SetOffsetX2(OUT_OF_SIGHT)?;
        target.SetRoot(&visual)?;
        dev.dcomp.Commit()?;
        Ok(Self {
            target,
            visual,
            revealed: false,
            target_bmp: None,
            dc,
            swap,
            dev,
        })
    }

    unsafe fn resize(&mut self, w: i32, h: i32) -> Result<()> {
        self.dc.SetTarget(None::<&ID2D1Image>);
        self.target_bmp = None;
        self.swap
            .ResizeBuffers(3, w as u32, h as u32, DXGI_FORMAT_B8G8R8A8_UNORM, DXGI_SWAP_CHAIN_FLAG(0))
    }

    /// Point the device context at the swap chain's back buffer. The bitmap
    /// over buffer 0 is made once per size and DPI (O14): with the flip
    /// model, D3D11 renames buffer 0 to the next back buffer on each present.
    unsafe fn begin(&mut self, dpi: f32) -> Result<()> {
        let bmp = match &self.target_bmp {
            Some((bmp, d)) if *d == dpi => bmp.clone(),
            _ => {
                self.target_bmp = None;
                let surface: IDXGISurface = self.swap.GetBuffer(0)?;
                let props = D2D1_BITMAP_PROPERTIES1 {
                    pixelFormat: PREMUL_BGRA,
                    dpiX: dpi,
                    dpiY: dpi,
                    bitmapOptions: D2D1_BITMAP_OPTIONS_TARGET | D2D1_BITMAP_OPTIONS_CANNOT_DRAW,
                    colorContext: ManuallyDrop::new(None),
                };
                let bmp = self.dc.CreateBitmapFromDxgiSurface(&surface, Some(&props))?;
                self.target_bmp = Some((bmp.clone(), dpi));
                bmp
            }
        };
        self.dc.SetTarget(&bmp);
        self.dc.SetDpi(dpi, dpi);
        self.dc.BeginDraw();
        Ok(())
    }

    /// Enseña lo que presenta, desde la próxima composición de Windows.
    unsafe fn reveal(&mut self) -> Result<()> {
        if !self.revealed {
            self.visual.SetOffsetX2(0.0)?;
            self.dev.dcomp.Commit()?;
            self.revealed = true;
        }
        Ok(())
    }

    /// Presenta los `w`×`h` píxeles de `soft`, su último dibujo. Solo sube la
    /// parte que tiene algo, que es mucho menos: lo demás es transparente.
    unsafe fn present_copy(&mut self, soft: &SoftTarget, w: i32, h: i32) -> Result<()> {
        let part = soft.painted(w, h);
        let size = D2D_SIZE_U {
            width: (part.right - part.left) as u32,
            height: (part.bottom - part.top) as u32,
        };
        let first = soft.bits.add(((part.top * soft.cap_w + part.left) * 4) as usize);
        let to = D2D_RECT_F {
            left: part.left as f32,
            top: part.top as f32,
            right: part.right as f32,
            bottom: part.bottom as f32,
        };
        let props = D2D1_BITMAP_PROPERTIES {
            pixelFormat: PREMUL_BGRA,
            dpiX: 96.0,
            dpiY: 96.0,
        };
        let dc: ID2D1RenderTarget = self.dc.cast()?;
        let bmp = dc.CreateBitmap(size, Some(first as *const c_void), soft.cap_w as u32 * 4, &props)?;
        self.begin(96.0)?;
        dc.SetTransform(&Matrix3x2::identity());
        dc.Clear(Some(&CLEAR));
        dc.DrawBitmap(&bmp, Some(&to), 1.0, D2D1_BITMAP_INTERPOLATION_MODE_NEAREST_NEIGHBOR, None);
        let ended = dc.EndDraw(None, None);
        self.end();
        ended?;
        self.swap.Present(1, DXGI_PRESENT(0)).ok()
    }

    /// The target is unset between frames (the glass pass points the same
    /// context at its own bitmaps); the bitmap stays for the next frame.
    unsafe fn end(&mut self) {
        self.dc.SetTarget(None::<&ID2D1Image>);
    }
}

// ---------------------------------------------------------------- Gfx

/// El cristal congelado del reposo largo (O23).
struct FrozenGlass {
    img: Image,
    /// Dónde va, en píxeles de la superficie.
    area: RECT,
    /// El cuerpo del notch que tiene dibujado, su radio y su hombro (DIPs), y
    /// la escala: con otro tamaño se estira por dentro (D528).
    shape: (Rect, f32, f32),
    scale: f32,
}

/// Where the island takes the mouse while the GPU renderer draws (the
/// layered window's own bitmap: alpha 1/255 inside, 0 elsewhere). DIPs.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct HitMask {
    /// A plain rectangle (the open island and its forgiving margin).
    pub rect: Option<Rect>,
    /// The island silhouette: body, bottom corner radius, shoulder.
    pub notch: Option<(Rect, f32, f32)>,
}

impl HitMask {
    fn bounds(&self) -> Option<Rect> {
        let a = self.rect;
        let b = self
            .notch
            .map(|(body, _, s)| Rect::new(body.x - s, body.y, body.w + 2.0 * s, body.h));
        [a, b].into_iter().flatten().reduce(union_rect)
    }

    /// Whether `p` (DIPs) is inside the mask: the same shapes the mask is
    /// filled with, so the app's own tests agree with where the window takes
    /// the mouse.
    #[cfg(test)]
    pub fn contains(&self, p: Point) -> bool {
        self.rect.is_some_and(|r| r.contains(p))
            || self
                .notch
                .is_some_and(|(body, radius, shoulder)| in_notch(body, radius, shoulder, p))
    }
}

/// `p` inside [`notch_segments`]' outline: from the top edge down, the body
/// with rounded bottom corners, and the concave shoulders flaring into the
/// edge beside it.
#[cfg(test)]
fn in_notch(body: Rect, radius: f32, shoulder: f32, p: Point) -> bool {
    if p.y < 0.0 || p.y >= body.bottom() {
        return false;
    }
    if p.x >= body.x && p.x < body.right() {
        let r = radius.min(body.h).min(body.w / 2.0).max(0.0);
        // max/min, not clamp (see in_rounded_rect).
        let cx = p.x.max(body.x + r).min(body.right() - r);
        let cy = p.y.min(body.bottom() - r);
        return (p.x - cx).hypot(p.y - cy) <= r;
    }
    // A shoulder: the corner between the edge and the body's side, outside
    // the arc from `shoulder` out along the edge to `shoulder` down the side
    // (an ellipse when the body is shorter than that).
    let (sw, sh) = (shoulder.max(0.0), shoulder.max(0.0).min(body.h));
    let out = if p.x < body.x { body.x - p.x } else { p.x - body.right() };
    if sw <= 0.0 || sh <= 0.0 || out > sw || p.y >= sh {
        return false;
    }
    let (u, v) = ((sw - out) / sw, (sh - p.y) / sh);
    u * u + v * v >= 1.0
}

/// La capacidad del DIB para un frame de `w`×`h` píxeles: cada lado hacia
/// arriba al múltiplo de 64.
fn dib_capacity(w: i32, h: i32) -> (i32, i32) {
    (((w.max(1) + 63) / 64) * 64, ((h.max(1) + 63) / 64) * 64)
}

/// Smallest rectangle holding both.
pub fn union_rect(a: Rect, b: Rect) -> Rect {
    let (x0, y0) = (a.x.min(b.x), a.y.min(b.y));
    Rect::new(x0, y0, a.right().max(b.right()) - x0, a.bottom().max(b.bottom()) - y0)
}

/// `r` (DIPs) as whole pixels, grown outwards by `pad` px and clamped to `w`×`h`.
pub fn px_rect(r: Rect, scale: f32, pad: i32, w: i32, h: i32) -> RECT {
    RECT {
        left: (((r.x * scale).floor() as i32) - pad).clamp(0, w),
        top: (((r.y * scale).floor() as i32) - pad).clamp(0, h),
        right: (((r.right() * scale).ceil() as i32) + pad).clamp(0, w),
        bottom: (((r.bottom() * scale).ceil() as i32) + pad).clamp(0, h),
    }
}

/// Smallest pixel rectangle holding both.
pub fn px_union(a: RECT, b: RECT) -> RECT {
    if a.right <= a.left || a.bottom <= a.top {
        return b;
    }
    if b.right <= b.left || b.bottom <= b.top {
        return a;
    }
    RECT {
        left: a.left.min(b.left),
        top: a.top.min(b.top),
        right: a.right.max(b.right),
        bottom: a.bottom.max(b.bottom),
    }
}

/// Scale by `s` about `p`.
pub fn scale_about(p: Point, s: f32) -> Matrix3x2 {
    Matrix3x2 {
        M11: s,
        M12: 0.0,
        M21: 0.0,
        M22: s,
        M31: p.x * (1.0 - s),
        M32: p.y * (1.0 - s),
    }
}

/// Text layouts are cached by everything that shapes them (not colour):
/// these and the text. The text is the inner key, looked up as `&str`, so a
/// hit allocates nothing (O43).
#[derive(Clone, Copy, PartialEq, Eq, Hash)]
struct LayoutKey {
    size: u32,
    weight: Weight,
    wrap: bool,
    align: Align,
    vcenter: bool,
    tabular: bool,
    line: u32,
    w: u32,
    h: u32,
    /// Shrunk to fit: a label. Measuring asks for the natural size.
    fit: bool,
    /// The language decides the shape of some Chinese characters.
    lang: notchi_core::i18n::Lang,
}

const PREMUL_BGRA: D2D1_PIXEL_FORMAT = D2D1_PIXEL_FORMAT {
    format: DXGI_FORMAT_B8G8R8A8_UNORM,
    alphaMode: D2D1_ALPHA_MODE_PREMULTIPLIED,
};
const CLEAR: D2D1_COLOR_F = D2D1_COLOR_F {
    r: 0.0,
    g: 0.0,
    b: 0.0,
    a: 0.0,
};

/// Un sitio fuera de la ventana, por grande que sea (píxeles).
const OUT_OF_SIGHT: f32 = 1.0e5;

pub struct Gfx {
    pub kit: Rc<Kit>,
    /// La GPU de todos los notches; `None`, siempre por software.
    shared: Option<Rc<GpuShared>>,
    /// Where drawing goes right now: the frame, or an offscreen layer.
    rt: ID2D1RenderTarget,
    /// The frame's render target; brushes and bitmaps are created on it.
    main: ID2D1RenderTarget,
    gpu: Option<GpuTarget>,
    /// La GPU que llega con el dibujo por software a la vista: presenta copias
    /// suyas, sin enseñarlas, hasta que toca el relevo (D529).
    warming: Option<GpuTarget>,
    soft: SoftTarget,
    /// Brush for the hit mask, on the software target.
    mask_brush: ID2D1SolidColorBrush,
    hwnd: HWND,
    /// Quién pide que las dos ventanas del notch no salgan en las capturas.
    capture: Capture,
    /// Windows no deja fuera la visual y el usuario pide que el notch no
    /// salga: se pinta por software, sin ella (D332).
    no_visual: bool,
    /// The window the GPU renderer's frames show in (made with the first GPU
    /// target), and where it was last put: (x, y, w, h) in screen pixels.
    visual: Option<HWND>,
    visual_at: Option<(i32, i32, i32, i32)>,
    /// Which renderer's picture has to stay up while they switch (D522).
    handover: Handover,
    /// What is left of the GPU renderer after it stops: its last frame stays in
    /// the visual window until a software one is up. It holds the device.
    leaving: Option<GpuTarget>,
    /// The software renderer drew this frame: there is something to push.
    soft_drawn: bool,
    /// The app shows the island; the visual window goes with it.
    shown: bool,
    /// Surface (= window) size in pixels.
    surf_w: i32,
    surf_h: i32,
    pub dpi: f32,
    brush: ID2D1SolidColorBrush,
    /// How content is painted (the theme, con la skin propia si la hay, D180).
    look: Look,
    /// Los acentos en lugar de los de la paleta: el énfasis de Rusty Files
    /// (D157) o los de la skin propia (D180).
    accents: Accents,
    /// Por tamaño, peso, ajuste de línea e idioma (el locale de DirectWrite, D147).
    formats: HashMap<(u32, Weight, bool, notchi_core::i18n::Lang), IDWriteTextFormat>,
    /// Con qué familia de letra se hicieron (`Kit::font_turn`).
    font_turn: u32,
    /// Text layouts with the frame they were last used in.
    layouts: HashMap<LayoutKey, HashMap<String, (IDWriteTextLayout, u64)>>,
    /// How many layouts `layouts` holds.
    layout_count: usize,
    bitmaps: HashMap<u64, ID2D1Bitmap>,
    /// The last few shapes drawn (O37).
    shapes: ShapeCache<ID2D1PathGeometry>,
    /// The frame each cached bitmap was last drawn in (O22: they age out like
    /// the text layouts; with the glass the GPU is never released, and a day
    /// of songs used to keep up to 48 old covers).
    used_bitmaps: HashMap<u64, u64>,
    /// Offscreen layers for [`Canvas::layered`], reused frame to frame: una
    /// por nivel, porque las que van una tras otra comparten la suya (D241).
    layers: Vec<ID2D1BitmapRenderTarget>,
    /// Cuántas capas hay abiertas, una dentro de otra.
    layers_open: usize,
    /// El primer fallo que dio un `Flush` en este frame. `Flush` lo devuelve
    /// y lo olvida, así que `EndDraw` ya no lo daría: lo da [`Gfx::end`].
    flush_error: Option<windows::core::Error>,
    /// Ya se apuntó en el log que las capas van por su respaldo.
    layer_warned: bool,
    /// Lo que falla a propósito al hacer una capa (solo en los tests, D241).
    #[cfg(test)]
    pub fail: Option<LayerPart>,
    /// Cada capa en su superficie, sin compartir (solo en los tests, D241).
    #[cfg(test)]
    pub own_layers: bool,
    frame_no: u64,
    /// Pixels the software present copies this frame.
    dirty: RECT,
    /// The next software present must copy the whole surface.
    soft_full: bool,
    /// The GPU renderer was released while idle (or not created yet: the app
    /// starts parked, O5); it comes back on `wake`.
    gpu_parked: bool,
    /// Los intentos de este notch de tener su superficie (D344).
    surface_tries: SurfaceTries,
    /// The renderer switched (GPU lost or started) since the app last asked.
    renderer_changed: bool,
    /// El sombreador y las texturas del cristal (solo GPU, hechos al usarlo
    /// por primera vez; D113).
    glass: Option<GlassPass>,
    /// El cristal congelado del reposo largo: se dibuja también por software,
    /// sin GPU (O23).
    frozen_glass: Option<FrozenGlass>,
    /// Un cristal vivo de mentira ([`Gfx::pretend_glass`]).
    #[cfg(test)]
    fake_glass: Option<Image>,
    /// El sombreador no puede correr aquí (no compiló, GPU antigua): ahumado.
    glass_broken: bool,
    glass_failures: u32,
    glass_ok: u32,
    /// `prepare_glass` dibujó el cristal de este frame.
    glass_drawn: bool,
    /// Los textos que se pintaron y dónde (solo en los tests: el banco de
    /// pintado sin pantalla del plan de internacionalización, 4.5).
    #[cfg(test)]
    pub drawn: Vec<Drawn>,
    #[cfg(test)]
    seen: Vec<Seen>,
    /// Lo que no se refleja con un idioma de derecha a izquierda.
    #[cfg(test)]
    pub upright: Vec<Rect>,
    /// Las zonas de clic del frame (las pone el banco).
    #[cfg(test)]
    pub zones: Vec<crate::ui::Hit>,
    /// Los recortes puestos (`Canvas::clip`), en el cuerpo entero.
    #[cfg(test)]
    clips: Vec<Rect>,
}

/// Las partes de una capa que un test puede hacer fallar.
#[cfg(test)]
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum LayerPart {
    Surface,
    Brush,
}

fn setup_target(rt: &ID2D1RenderTarget) {
    unsafe {
        rt.SetTextAntialiasMode(D2D1_TEXT_ANTIALIAS_MODE_GRAYSCALE);
        rt.SetAntialiasMode(D2D1_ANTIALIAS_MODE_PER_PRIMITIVE);
    }
}

impl Gfx {
    /// Un `Gfx` para una ventana normal (la de ajustes, D106): siempre por
    /// software, a un DIB que `blit_to` copia en la ventana en `WM_PAINT`.
    pub fn software(dpi: f32, hwnd: HWND) -> Result<Self> {
        Self::build(dpi, hwnd, Kit::new()?, None)
    }

    /// Copia en `hdc` la parte `r` (píxeles) del último frame por software:
    /// solo lo que Windows pide repintar (O40). En una ventana con el marco del
    /// revés (`turned`, D220), `r` viene contado desde la derecha y `BitBlt`
    /// volcaría la imagen: se deshacen las dos cosas.
    pub fn blit_to(&self, hdc: HDC, mut r: RECT, turned: bool) {
        if turned {
            unsafe { SetLayout(hdc, DC_LAYOUT(0)) };
            (r.left, r.right) = (self.surf_w - r.right, self.surf_w - r.left);
        }
        let (x0, y0) = (r.left.clamp(0, self.surf_w), r.top.clamp(0, self.surf_h));
        let (x1, y1) = (r.right.clamp(x0, self.surf_w), r.bottom.clamp(y0, self.surf_h));
        if x1 > x0 && y1 > y0 {
            unsafe {
                let _ = BitBlt(hdc, x0, y0, x1 - x0, y1 - y0, self.soft.mem_dc, x0, y0, SRCCOPY);
            }
        }
    }

    /// El de un notch, que se pinta en `hwnd` y usa la GPU de todos.
    pub fn new(dpi: f32, hwnd: HWND, shared: &Rc<GpuShared>) -> Result<Self> {
        Self::build(dpi, hwnd, shared.kit.clone(), Some(shared.clone()))
    }

    fn build(dpi: f32, hwnd: HWND, kit: Rc<Kit>, shared: Option<Rc<GpuShared>>) -> Result<Self> {
        unsafe {
            let soft = SoftTarget::new(&kit.d2d)?;
            let mask_brush = soft.rt.CreateSolidColorBrush(&d2d_color(Color::black(1.0 / 255.0)), None)?;
            let main: ID2D1RenderTarget = soft.rt.cast()?;
            setup_target(&main);
            let brush = main.CreateSolidColorBrush(&d2d_color(Color::white(1.0)), None)?;
            Ok(Gfx {
                kit,
                shared,
                rt: main.clone(),
                main,
                gpu: None,
                warming: None,
                soft,
                mask_brush,
                hwnd,
                capture: Capture::default(),
                no_visual: false,
                visual: None,
                visual_at: None,
                handover: Handover::default(),
                leaving: None,
                soft_drawn: false,
                shown: false,
                surf_w: 0,
                surf_h: 0,
                dpi,
                brush,
                look: look::CLASSIC,
                accents: Accents::default(),
                formats: HashMap::new(),
                font_turn: 0,
                layouts: HashMap::new(),
                layout_count: 0,
                bitmaps: HashMap::new(),
                shapes: ShapeCache::default(),
                used_bitmaps: HashMap::new(),
                layers: Vec::new(),
                layers_open: 0,
                flush_error: None,
                layer_warned: false,
                #[cfg(test)]
                fail: None,
                #[cfg(test)]
                own_layers: false,
                frame_no: 0,
                dirty: RECT::default(),
                soft_full: true,
                // O5: se nace aparcado, como tras el reposo de D25. El notch
                // cerrado y quieto se dibuja por software; la GPU llega con el
                // primer movimiento real, al abrir o con el cristal (`wake`).
                gpu_parked: true,
                surface_tries: SurfaceTries::default(),
                renderer_changed: false,
                glass: None,
                glass_broken: false,
                glass_failures: 0,
                glass_ok: 0,
                glass_drawn: false,
                frozen_glass: None,
                #[cfg(test)]
                fake_glass: None,
                #[cfg(test)]
                drawn: Vec::new(),
                #[cfg(test)]
                seen: Vec::new(),
                #[cfg(test)]
                upright: Vec::new(),
                #[cfg(test)]
                zones: Vec::new(),
                #[cfg(test)]
                clips: Vec::new(),
            })
        }
    }

    pub fn scale(&self) -> f32 {
        self.dpi / 96.0
    }

    pub fn set_dpi(&mut self, dpi: f32) {
        if dpi != self.dpi {
            self.dpi = dpi;
            self.layers.clear();
        }
    }

    /// Los acentos con los que se pinta (D157, D180); los de serie, ninguno.
    pub fn set_accents(&mut self, accents: Accents) {
        self.accents = accents;
    }

    /// The colour to paint for `c`: the look's, with the accents in place of the palette's.
    /// Sin inline: se llama desde cada trazo y, copiada en cada sitio, costaba
    /// ~190 KB de exe (D180).
    #[inline(never)]
    fn paint(&self, c: Color) -> Color {
        self.accents.apply(self.look.paint(c))
    }

    #[inline(never)]
    fn paint_text(&self, c: Color) -> Color {
        self.accents.apply(self.look.paint_text(c))
    }

    /// Paint with `look` from the next frame on.
    pub fn set_look(&mut self, look: Look) {
        self.look = look;
    }

    /// Con qué se pintó el último frame.
    pub fn look(&self) -> Look {
        self.look
    }

    /// The GPU renderer draws: the window's bitmap must carry the hit mask.
    pub fn needs_hit_mask(&self) -> bool {
        self.gpu.is_some()
    }

    /// La GPU está al llegar y aún se ve el dibujo por software: el relevo
    /// necesita más frames (D529).
    pub fn handing_over(&self) -> bool {
        self.warming.is_some()
    }

    /// Dibuja, o está a punto, una GPU de verdad: ni WARP ni el controlador
    /// básico de Microsoft, que valen para que salga bien, no para ir a ritmo.
    pub fn real_gpu(&self) -> bool {
        let g = self.gpu.as_ref().or(self.warming.as_ref());
        g.is_some_and(|g| !g.dev.warp && !g.dev.soft_adapter)
    }

    /// Whether the renderer switched since the last call. The window's own
    /// bitmap then holds the other renderer's content (a hit mask, or a
    /// software frame): the app must redraw and push everything again.
    pub fn take_renderer_changed(&mut self) -> bool {
        std::mem::take(&mut self.renderer_changed)
    }

    /// Size the surface (and so the window) to `w`×`h` pixels.
    pub fn set_surface(&mut self, w: i32, h: i32) -> Result<()> {
        let (w, h) = (w.max(1), h.max(1));
        if (w, h) == (self.surf_w, self.surf_h) {
            return Ok(());
        }
        self.surf_w = w;
        self.surf_h = h;
        self.layers.clear();
        self.soft_full = true;
        self.soft.fit_capacity(w, h)?;
        if let Some(g) = self.gpu.as_mut().or(self.warming.as_mut()) {
            if let Err(e) = unsafe { g.resize(w, h) } {
                self.gpu_lost("resize", e);
            }
        }
        Ok(())
    }

    /// Switch drawing to `main` (a new renderer): device resources start over.
    fn use_main(&mut self, main: ID2D1RenderTarget) -> Result<()> {
        setup_target(&main);
        self.brush = unsafe { main.CreateSolidColorBrush(&d2d_color(Color::white(1.0)), None)? };
        self.rt = main.clone();
        self.main = main;
        self.bitmaps.clear();
        self.layers.clear();
        Ok(())
    }

    /// Start (or restart) the GPU renderer when it's allowed and missing.
    fn ensure_gpu(&mut self) {
        self.sync_gpu();
        // One composition target per window: what the last GPU left goes first,
        // with this frame in software.
        if self.gpu.is_some() || self.leaving.is_some() || !self.wants_gpu() || self.surf_w <= 0 {
            return;
        }
        if self.warming.is_some() {
            return self.take_over_unseen();
        }
        let Some(shared) = self.shared.clone() else { return };
        let started = std::time::Instant::now();
        // Mientras llega, los frames siguen por software (O30).
        let Some(dev) = shared.device() else { return };
        match self.make_target(&dev) {
            Ok(true) => {}
            Ok(false) => return,
            // El dispositivo va bien: el fallo es de este notch, y los demás
            // no lo pagan.
            Err(e) if dev.alive() && e.code() != E_NOTIMPL => {
                self.surface_tries.failed();
                crate::pwarn!("renderer: no GPU surface for this notch ({e})");
                return;
            }
            Err(e) => return shared.lost(&dev, "start", &e),
        }
        self.surface_tries.forget();
        crate::pinfo!(
            "renderer: GPU ({}), DirectComposition, {}x{} px, device in {} ms on its own thread, up in {} ms",
            if dev.warp { "WARP" } else { "hardware" },
            self.surf_w,
            self.surf_h,
            dev.ms,
            started.elapsed().as_millis()
        );
        self.visual_at = None;
        self.take_over_unseen();
    }

    /// Sin un dibujo por software a la vista, la GPU no tiene a qué esperar. Con
    /// él, el relevo es cosa de [`Gfx::present`] (D529).
    fn take_over_unseen(&mut self) {
        if !(self.shown && self.handover.warming()) {
            self.take_over();
        }
    }

    /// La GPU que llegó pasa a dibujar.
    fn take_over(&mut self) {
        let Some(g) = self.warming.take() else { return };
        match g.dc.cast().and_then(|m| self.use_main(m)) {
            Ok(()) => {
                self.gpu = Some(g);
                self.renderer_changed = true;
            }
            Err(e) => {
                self.warming = Some(g);
                self.gpu_lost("start", e);
            }
        }
    }

    /// La ventana visual, si aún no la hay, y lo de este notch en `dev`. False:
    /// sin visual, porque saldría en las capturas; se sigue por software.
    fn make_target(&mut self, dev: &Rc<Device>) -> Result<bool> {
        if self.visual.is_none() {
            let (v, done) = crate::window::create_visual_window(self.hwnd, self.capture.is_out())?;
            self.adopt_visual(v, done);
        }
        let Some(visual) = self.visual else {
            return Ok(false);
        };
        self.warming = Some(unsafe { GpuTarget::new(dev.clone(), visual, self.surf_w, self.surf_h) }?);
        Ok(true)
    }

    /// La ventana visual es `v`. `done`: nació como toca para las capturas.
    fn adopt_visual(&mut self, v: HWND, done: bool) {
        self.visual = Some(v);
        if !done {
            self.visual_refused();
        }
    }

    /// Windows no deja la visual fuera de las capturas (D332): o se pinta sin
    /// ella, en la del notch, que sí lo está, o las dos vuelven a ellas.
    fn visual_refused(&mut self) {
        if !self.capture.visual_refused() {
            crate::pwarn!("capture: Windows refused to leave the visual window out; notch back in");
            for w in self.windows() {
                crate::window::set_affinity(w, false);
            }
            return;
        }
        crate::pwarn!("capture: Windows refused to leave the visual window out; staying on software to keep the notch out");
        self.no_visual = true;
        self.drop_gpu();
        // Que no salga en la grabación va antes que no parpadear.
        self.end_leaving();
        if let Some(v) = self.visual.take() {
            unsafe {
                let _ = DestroyWindow(v);
            }
        }
    }

    /// Pinta sin GPU para no salir en las capturas, y no la va a usar.
    pub fn without_visual(&self) -> bool {
        self.no_visual
    }

    #[cfg(test)]
    pub fn lose_visual(&mut self) {
        self.no_visual = true;
    }

    /// Si otro notch perdió el dispositivo, lo de este ya no vale: se suelta
    /// antes de dibujar nada con él.
    pub fn sync_gpu(&mut self) {
        if self.gpu_stale() {
            self.drop_gpu();
        }
    }

    fn gpu_stale(&self) -> bool {
        matches!((self.gpu.as_ref().or(self.warming.as_ref()), &self.shared), (Some(g), Some(s)) if !s.is_current(&g.dev))
    }

    /// Pinta con la GPU, o lo hará en cuanto la haya.
    pub fn wants_gpu(&self) -> bool {
        !self.gpu_parked && self.gpu_allowed()
    }

    /// Este notch puede pintar con la GPU, aunque ahora esté suelta.
    fn gpu_allowed(&self) -> bool {
        !self.no_visual && !self.gave_up() && self.shared.as_ref().is_some_and(|s| s.allowed())
    }

    /// Este notch no pudo tener su superficie y pinta por software hasta que
    /// se suelte el dispositivo.
    pub fn gave_up(&self) -> bool {
        self.surface_tries.gave_up()
    }

    /// Al llegar o perderse el dispositivo (`WM_APP_GPU_READY`): este notch lo
    /// esperaba, o tiene el de antes, y necesita un frame.
    pub fn gpu_news(&self) -> bool {
        self.gpu_stale() || (self.gpu.is_none() && self.warming.is_none() && self.wants_gpu())
    }

    /// The device was lost (driver update, GPU reset) or a call failed:
    /// draw in software until the GPU renderer can be rebuilt.
    fn gpu_lost(&mut self, what: &str, e: windows::core::Error) {
        if let (Some(s), Some(g)) = (&self.shared, self.gpu.as_ref().or(self.warming.as_ref())) {
            s.lost(&g.dev, what, &e);
        }
        self.drop_gpu();
    }

    /// Let go of what is ours on the GPU and draw in software from the next frame.
    fn drop_gpu(&mut self) {
        // El cristal vive en el dispositivo: se va con él.
        self.glass = None;
        if self.warming.take().is_some() {
            // No llegó a verse nada suyo, y lo que se pinta es de software.
            self.handover.gpu_gone();
            self.hide_visual();
            self.visual_at = None;
            return;
        }
        // The software renderer draws in the island's own window, which has only
        // the hit mask now: until its first frame, this last one stays (D522).
        let in_sight = self.shown && self.visual_at.is_some();
        if let Some(last) = self.gpu.take() {
            self.leaving = Some(last);
            if !(self.handover.gpu_gone() && in_sight) {
                self.end_leaving();
            }
        }
        self.visual_at = None;
        self.renderer_changed = true;
        self.soft_full = true;
        if let Ok(m) = self.soft.rt.cast::<ID2D1RenderTarget>() {
            let _ = self.use_main(m);
        }
    }

    /// The visual window and the last frame in it go, if they were still up.
    fn end_leaving(&mut self) {
        let Some(last) = self.leaving.take() else { return };
        self.hide_visual();
        drop(last);
    }

    fn hide_visual(&self) {
        if let Some(v) = self.visual {
            unsafe {
                let _ = ShowWindow(v, SW_HIDE);
            }
        }
    }

    /// Idle for a while: release what is ours on the GPU and the frame caches,
    /// so that with the device gone ([`GpuShared::release`]) the process sits
    /// near the software renderer's memory. `wake` brings it back.
    pub fn release_gpu_for_idle(&mut self) {
        self.surface_tries.forget();
        if self.gpu.is_none() && self.warming.is_none() {
            return;
        }
        self.drop_gpu();
        self.drop_texts();
        // Los iconos y las formas son de la fábrica: se quedan (O37).
        self.gpu_parked = true;
    }

    /// Suelta los textos ya medidos y sus formatos.
    fn drop_texts(&mut self) {
        self.layouts.clear();
        self.layout_count = 0;
        self.formats.clear();
    }

    /// Something will move: the GPU renderer may start again at the next frame.
    pub fn wake(&mut self) {
        self.gpu_parked = false;
    }

    pub fn gpu_active(&self) -> bool {
        self.gpu.is_some()
    }

    /// El sombreador del cristal, hecho al usarlo por primera vez. False con
    /// el renderer por software, con WARP o donde no pueda correr (el notch
    /// pinta entonces el ahumado).
    fn ensure_glass(&mut self) -> bool {
        if self.glass.is_some() {
            return true;
        }
        if self.glass_broken {
            return false;
        }
        let Some(g) = self.gpu.as_ref().filter(|g| !g.dev.soft_adapter) else {
            return false;
        };
        match g.dev.shader().and_then(|s| unsafe { GlassPass::new(s, &g.dc) }) {
            Ok(p) => {
                self.glass = Some(p);
                true
            }
            Err(e) => {
                self.no_glass_pass(e);
                false
            }
        }
    }

    /// No se pudo preparar el cristal. Si es que se perdió el dispositivo,
    /// vuelve con el siguiente; si no, aquí no puede correr.
    fn no_glass_pass(&mut self, e: windows::core::Error) {
        if crate::gpu::is_loss(&e) {
            self.gpu_lost("glass", e);
        } else {
            crate::pwarn!("glass: no glass shader here ({e}); smoke style");
            self.glass_broken = true;
        }
    }

    /// Cristal: entrega una copia de la pantalla (BGRA, el rectángulo de la
    /// ventana) y la esmerila con `sigmas`. False si aquí no sirve (software,
    /// sin sombreador).
    pub fn glass_copy(&mut self, px: &[u8], w: i32, h: i32, sigmas: (f32, f32), quality: notchi_core::glass_prefs::BlurQuality) -> bool {
        if !self.ensure_glass() {
            return false;
        }
        let scale = self.scale();
        let (Some(g), Some(p)) = (self.gpu.as_ref(), self.glass.as_mut()) else {
            return false;
        };
        match unsafe { p.set_copy(&g.dev.d3d, &g.dev.ctx, &g.dc, px, w, h, scale, sigmas, quality) } {
            Ok(()) => true,
            Err(e) => {
                crate::pwarn!("glass: uploading the screen copy failed ({e})");
                false
            }
        }
    }

    /// Suelta la copia de la pantalla de la GPU.
    pub fn glass_clear_copy(&mut self) {
        if let Some(p) = self.glass.as_mut() {
            p.clear_copy();
        }
    }

    /// Hay una copia de la pantalla en la GPU (se pierde con el dispositivo;
    /// la app vuelve a subir la última cuando esto da false).
    /// El sombreador del cristal puede correr aquí (no se rompió al
    /// compilarlo ni al dibujar): si no, ni copia de pantalla ni GPU por él.
    pub fn glass_available(&self) -> bool {
        !self.glass_broken && !self.no_visual
    }

    /// El cristal puede llegar: hay una GPU de verdad, o está pedida.
    pub fn glass_coming(&self) -> bool {
        let here = self.gpu.is_some() || self.warming.is_some();
        self.glass_available() && if here { self.real_gpu() } else { self.gpu_allowed() }
    }

    /// Guarda en memoria el cristal que se dibujó en `area` (píxeles de la
    /// superficie) para el reposo largo (O23). True si ya lo hay.
    pub fn freeze_glass(&mut self, area: RECT) -> bool {
        if self.has_frozen_glass(area, false) {
            return true;
        }
        let scale = self.scale();
        let (Some(g), Some(p)) = (self.gpu.as_ref(), self.glass.as_ref()) else {
            return false;
        };
        match unsafe { p.read_output(&g.dev.d3d, &g.dev.ctx, area) } {
            Ok((w, h, px, shape)) => {
                self.frozen_glass = Some(FrozenGlass {
                    img: ImageData::new(w, h, px),
                    area,
                    shape,
                    scale,
                });
                crate::pinfo!("glass: frozen for the long rest");
                true
            }
            Err(e) => {
                crate::pwarn!("glass: could not freeze it ({e})");
                false
            }
        }
    }

    /// Un cristal congelado de mentira, para probar lo que se pinta encima sin
    /// GPU.
    #[cfg(test)]
    pub fn pretend_frozen(&mut self, img: Arc<ImageData>, area: RECT, shape: (Rect, f32, f32)) {
        let scale = self.scale();
        self.frozen_glass = Some(FrozenGlass { img, area, shape, scale });
    }

    /// Lo mismo, como si lo acabara de dibujar el motor: del tamaño de la
    /// superficie, a escala 1.
    #[cfg(test)]
    pub fn pretend_glass(&mut self, img: Arc<ImageData>) {
        self.fake_glass = Some(img);
    }

    /// Hay un cristal congelado para `area` (el que `Canvas::frozen_glass`
    /// dibuja en lugar del vivo). `waking`: el vivo está al llegar, y mientras
    /// vale también para otro tamaño del notch.
    pub fn has_frozen_glass(&self, area: RECT, waking: bool) -> bool {
        self.frozen_glass
            .as_ref()
            .is_some_and(|f| f.area == area || (waking && f.scale == self.scale()))
    }

    /// Con un estilo sin cristal, el congelado del de antes sobra.
    pub fn forget_frozen_glass(&mut self) {
        self.frozen_glass = None;
    }

    pub fn glass_has_copy(&self) -> bool {
        self.glass.as_ref().is_some_and(|p| p.has_copy())
    }

    /// Dibuja el cristal de este frame (antes de [`Gfx::begin`]) dentro de
    /// `area` (píxeles de la superficie). False: el frame pinta el ahumado.
    pub fn prepare_glass(&mut self, params: &GlassParams, area: RECT) -> bool {
        self.glass_drawn = false;
        // (Sin arrancar la GPU desde aquí: eso lo hace `begin`, una vez por frame.)
        if !self.ensure_glass() {
            return false;
        }
        let (w, h, dpi) = (self.surf_w, self.surf_h, self.dpi);
        let (Some(g), Some(p)) = (self.gpu.as_ref(), self.glass.as_mut()) else {
            return false;
        };
        match unsafe { p.render(&g.dev.d3d, &g.dev.ctx, &g.dc, w, h, dpi, params, area) } {
            Ok(()) => {
                self.glass_drawn = true;
                // El cristal vivo otra vez: fuera el congelado (O23).
                self.frozen_glass = None;
                // Un rato largo sin fallos perdona los de antes (reinicios del driver).
                self.glass_ok = self.glass_ok.saturating_add(1);
                if self.glass_ok > 600 {
                    self.glass_failures = 0;
                }
                true
            }
            Err(e) => {
                self.glass_ok = 0;
                self.glass_failures += 1;
                crate::pwarn!("glass: drawing failed ({e})");
                self.glass = None;
                if self.glass_failures >= 3 {
                    self.glass_broken = true;
                    crate::pwarn!("glass: smoke style from now on");
                }
                false
            }
        }
    }

    /// Start a frame; `dirty` is the part of the surface (pixels) that changes.
    /// Returns a canvas in DIPs.
    pub fn begin(&mut self, dirty: RECT) -> Result<Canvas<'_>> {
        #[cfg(test)]
        {
            self.seen.clear();
            self.upright.clear();
            self.clips.clear();
        }
        self.ensure_gpu();
        if self.font_turn != self.kit.font_turn() {
            self.font_turn = self.kit.font_turn();
            self.drop_texts();
        }
        self.layers_open = 0;
        self.flush_error = None;
        self.frame_no += 1;
        let full = RECT {
            left: 0,
            top: 0,
            right: self.surf_w,
            bottom: self.surf_h,
        };
        self.dirty = if self.soft_full { full } else { px_union(RECT::default(), dirty) };
        if let Some(g) = self.gpu.as_mut() {
            if let Err(e) = unsafe { g.begin(self.dpi) } {
                self.gpu_lost("begin", e);
                self.dirty = full;
            }
        }
        unsafe {
            self.soft_drawn = false;
            if self.gpu.is_none() {
                self.soft.begin(self.surf_w, self.surf_h, self.dpi)?;
                self.soft_drawn = true;
            }
            self.main.SetTransform(&Matrix3x2::identity());
            if self.gpu.is_some() {
                self.main.Clear(Some(&CLEAR));
            } else {
                // Only the dirty part: the rest of the DIB is already clear.
                let s = self.scale();
                let d = self.dirty;
                let r = D2D_RECT_F {
                    left: d.left as f32 / s,
                    top: d.top as f32 / s,
                    right: d.right as f32 / s,
                    bottom: d.bottom as f32 / s,
                };
                self.main.PushAxisAlignedClip(&r, D2D1_ANTIALIAS_MODE_ALIASED);
                self.main.Clear(Some(&CLEAR));
                self.main.PopAxisAlignedClip();
            }
        }
        self.rt = self.main.clone();
        Ok(Canvas {
            g: self,
            alpha: 1.0,
            mirrored: false,
        })
    }

    /// Finish the frame. Evicts bitmaps and text layouts that weren't used
    /// recently once the caches grow large.
    pub fn end(&mut self) -> Result<()> {
        self.glass_drawn = false;
        self.rt = self.main.clone();
        let ended = unsafe { self.main.EndDraw(None, None) };
        let r = self.flush_error.take().map_or(ended, Err);
        if let Some(g) = self.gpu.as_mut() {
            unsafe { g.end() };
            if let Err(e) = &r {
                self.gpu_lost("draw", e.clone());
            }
        } else if r.is_err() {
            // Tras un fallo se enlaza de nuevo, como hacía cada frame (D240).
            self.soft.bound = None;
        }
        if self.frame_no.is_multiple_of(120) || self.bitmaps.len() > 48 {
            let keep_after = self.frame_no.saturating_sub(if self.bitmaps.len() > 48 { 0 } else { 240 });
            let used = &mut self.used_bitmaps;
            used.retain(|_, f| *f >= keep_after);
            self.bitmaps.retain(|k, _| used.contains_key(k));
        }
        if self.frame_no.is_multiple_of(120) || self.layout_count > 1500 {
            let keep_after = self.frame_no.saturating_sub(if self.layout_count > 1500 { 2 } else { 240 });
            let mut count = 0;
            self.layouts.retain(|_, texts| {
                texts.retain(|_, (_, used)| *used >= keep_after);
                count += texts.len();
                !texts.is_empty()
            });
            self.layout_count = count;
        }
        r
    }

    /// Show the frame. The window sits at (`x`, `y`) screen pixels.
    pub fn present(&mut self, x: i32, y: i32) -> Result<()> {
        if self.gpu.is_some() {
            self.place_visual(x, y);
        }
        if let Some(g) = self.gpu.as_ref() {
            if let Err(e) = unsafe { g.swap.Present(1, DXGI_PRESENT(0)) }.ok() {
                self.gpu_lost("present", e.clone());
                return Err(e);
            }
            if let Some(s) = &self.shared {
                s.presented();
            }
            self.handover.gpu_presented();
            return Ok(());
        }
        // The GPU was lost while drawing this frame: the DIB has the hit mask,
        // not the notch. The next one is in software and whole.
        if !std::mem::take(&mut self.soft_drawn) {
            return Ok(());
        }
        // El frame del relevo se ve ya en la visual, y no en la ventana del
        // notch: quien llama le pone la máscara (D529).
        if self.handover.ready() && self.warm_up(x, y) {
            // Si no puede, se queda el dibujo que había hasta el siguiente.
            self.take_over();
            return Ok(());
        }
        let dirty = std::mem::take(&mut self.dirty);
        let r = unsafe {
            self.soft
                .push(self.hwnd, x, y, self.surf_w, self.surf_h, (!self.soft_full).then_some(dirty))
        };
        if r.is_ok() {
            self.soft_full = false;
            self.handover.software_shown();
            self.end_leaving();
            self.warm_up(x, y);
        }
        r
    }

    /// La GPU que llega presenta el mismo frame, sin enseñarlo: al relevarse ya
    /// tiene uno a punto (D529). False: no hay, o se perdió.
    fn warm_up(&mut self, x: i32, y: i32) -> bool {
        let (w, h) = (self.surf_w, self.surf_h);
        let Some(g) = self.warming.as_mut() else { return false };
        // SAFETY: el DIB tiene esos píxeles (`set_surface`), y nadie los escribe.
        if let Err(e) = unsafe { g.present_copy(&self.soft, w, h) } {
            self.gpu_lost("first frames", e);
            return false;
        }
        self.handover.gpu_presented();
        // Puede borrar el DIB, que ya está en la GPU.
        self.place_visual(x, y);
        true
    }

    /// GPU renderer: put the visual window where the island's window is,
    /// (`x`, `y`) at the surface's size, before a frame shows in it.
    fn place_visual(&mut self, x: i32, y: i32) {
        let Some(v) = self.visual else { return };
        let at = (x, y, self.surf_w, self.surf_h);
        if self.visual_at == Some(at) {
            return;
        }
        match unsafe { self.soft.push_clear(v, x, y, self.surf_w, self.surf_h) } {
            Ok(()) => {
                self.visual_at = Some(at);
                // Borró el DIB: el siguiente dibujo por software es entero.
                self.soft_full = true;
                if self.shown {
                    unsafe {
                        let _ = ShowWindow(v, SW_SHOWNOACTIVATE);
                    }
                }
            }
            Err(e) => crate::pwarn!("visual window: placing it failed ({e})"),
        }
    }

    /// Las ventanas de este notch: la suya y la visual, desde que la hubo. Las
    /// dos llevan sus píxeles: quien lo deje fuera de una captura, sea la de
    /// todos o la copia del cristal, tiene que nombrar las dos.
    pub fn windows(&self) -> Vec<HWND> {
        [Some(self.hwnd), self.visual].into_iter().flatten().collect()
    }

    /// `by` pide que este notch no salga en las capturas, o deja de pedirlo.
    /// True si Windows lo tiene como toca. Quién lo pide lo lleva
    /// `core::capture` (D113, D117, D332).
    pub fn leave_out(&mut self, by: By, on: bool) -> bool {
        use crate::window::set_affinity;
        let was = self.capture.is_out();
        let (hwnd, visual) = (self.hwnd, self.visual);
        let done = self.capture.ask(by, on, |out| {
            // Al volver, las dos, aunque una falle. Al salir, primero la del
            // notch: sin ella no hay nada que esconder.
            let own = set_affinity(hwnd, out);
            let other = out || visual.is_none_or(|v| set_affinity(v, false));
            if !own && out {
                set_affinity(hwnd, false);
                crate::pwarn!("capture: Windows refused to leave the notch out");
            } else if !own || !other {
                crate::pwarn!("capture: putting the notch back in failed");
            }
            own && other
        });
        if !self.capture.by_user() {
            // Ya se puede ver: la GPU vuelve cuando haga falta.
            self.no_visual = false;
        }
        let out = self.capture.is_out();
        if out && !was && visual.is_some_and(|v| !set_affinity(v, true)) {
            self.visual_refused();
        }
        if self.capture.is_out() != was {
            crate::pinfo!("capture: notch {}", if was { "back in" } else { "left out" });
        }
        done && (!on || self.capture.is_out())
    }

    /// La ventana visual de DirectComposition, si el renderer GPU la usa.
    pub fn visual_hwnd(&self) -> Option<HWND> {
        let gpu = self.gpu.is_some() || self.warming.is_some();
        self.visual.filter(|_| gpu && self.visual_at.is_some())
    }

    /// La ventana visual, si además se está enseñando (D420).
    pub fn visual_in_sight(&self) -> Option<HWND> {
        self.visual_hwnd().filter(|_| self.shown)
    }

    /// Windows pudo mover la ventana visual: el próximo frame la recoloca.
    pub fn forget_place(&mut self) {
        self.visual_at = None;
    }

    /// The app shows or hides the island: the visual window follows while
    /// the GPU renderer draws in it.
    pub fn set_shown(&mut self, on: bool) {
        self.shown = on;
        if !on {
            self.end_leaving();
        }
        if let Some(v) = self.visual_hwnd() {
            unsafe {
                let _ = ShowWindow(v, if on { SW_SHOWNOACTIVATE } else { SW_HIDE });
            }
        }
    }

    /// GPU renderer: update the window's own bitmap, an invisible mask that
    /// decides where the island takes the mouse. `prev` is the last mask
    /// pushed (only the area of either is redrawn).
    pub fn push_hit_mask(&mut self, x: i32, y: i32, mask: &HitMask, prev: Option<&HitMask>) -> Result<()> {
        let s = self.scale();
        let (w, h) = (self.surf_w, self.surf_h);
        let full = RECT {
            left: 0,
            top: 0,
            right: w,
            bottom: h,
        };
        let area = |m: &HitMask| m.bounds().map(|b| px_rect(b, s, 2, w, h)).unwrap_or_default();
        let dirty = match prev {
            Some(p) if !self.soft_full => px_union(area(p), area(mask)),
            _ => full,
        };
        let notch = mask
            .notch
            .and_then(|(body, radius, shoulder)| self.shape(&notch_segments(body, radius, shoulder), true).ok());
        unsafe {
            self.soft.begin(w, h, self.dpi)?;
            let rt = &self.soft.rt;
            rt.SetTransform(&Matrix3x2::identity());
            let r = D2D_RECT_F {
                left: dirty.left as f32 / s,
                top: dirty.top as f32 / s,
                right: dirty.right as f32 / s,
                bottom: dirty.bottom as f32 / s,
            };
            rt.PushAxisAlignedClip(&r, D2D1_ANTIALIAS_MODE_ALIASED);
            rt.Clear(Some(&CLEAR));
            if let Some(r) = mask.rect {
                rt.FillRectangle(&rectf(r), &self.mask_brush);
            }
            if let Some(geo) = &notch {
                rt.FillGeometry(geo, &self.mask_brush, None);
            }
            rt.PopAxisAlignedClip();
            if let Err(e) = rt.EndDraw(None, None) {
                self.soft.bound = None;
                return Err(e);
            }
            let full_push = self.soft_full || prev.is_none();
            // Las dos órdenes seguidas, para que entren en la misma composición:
            // aparece el dibujo de la GPU y se borra el de software (D529).
            if let Some(g) = self.gpu.as_mut() {
                g.reveal()?;
            }
            self.soft.push(self.hwnd, x, y, w, h, (!full_push).then_some(dirty))?;
        }
        self.handover.mask_shown();
        self.soft_full = false;
        Ok(())
    }

    /// The offscreen layer of the current nesting level, the size of the
    /// surface (see [`Canvas::layered`]).
    fn layer(&mut self) -> Result<ID2D1BitmapRenderTarget> {
        #[cfg(test)]
        if self.fail == Some(LayerPart::Surface) {
            return Err(windows::Win32::Foundation::E_FAIL.into());
        }
        #[cfg(test)]
        if self.own_layers {
            self.layers.clear();
        }
        if let Some(l) = self.layers.get(self.layers_open) {
            return Ok(l.clone());
        }
        let s = self.scale();
        let px = D2D_SIZE_U {
            width: self.surf_w.max(1) as u32,
            height: self.surf_h.max(1) as u32,
        };
        let dip = D2D_SIZE_F {
            width: px.width as f32 / s,
            height: px.height as f32 / s,
        };
        let l = unsafe {
            self.main.CreateCompatibleRenderTarget(
                Some(&dip),
                Some(&px),
                Some(&PREMUL_BGRA),
                D2D1_COMPATIBLE_RENDER_TARGET_OPTIONS_NONE,
            )?
        };
        setup_target(&l.cast()?);
        self.layers.push(l.clone());
        Ok(l)
    }

    /// La forma `segs` y el pincel que la rellena con `bmp`, para recortar una
    /// capa a la silueta ([`Canvas::layered_in`]).
    fn layer_fill(&mut self, segs: &[Seg], bmp: &ID2D1Bitmap, alpha: f32, xf: Matrix3x2) -> Result<(ID2D1PathGeometry, ID2D1BitmapBrush)> {
        #[cfg(test)]
        if self.fail == Some(LayerPart::Brush) {
            return Err(windows::Win32::Foundation::E_FAIL.into());
        }
        let shape = self.shape(segs, true)?;
        let props = D2D1_BITMAP_BRUSH_PROPERTIES {
            extendModeX: D2D1_EXTEND_MODE_CLAMP,
            extendModeY: D2D1_EXTEND_MODE_CLAMP,
            interpolationMode: D2D1_BITMAP_INTERPOLATION_MODE_LINEAR,
        };
        let look = D2D1_BRUSH_PROPERTIES {
            opacity: alpha,
            transform: xf,
        };
        let brush = unsafe { self.rt.CreateBitmapBrush(bmp, Some(&props), Some(&look))? };
        Ok((shape, brush))
    }

    /// Recorta lo que se pinte a la silueta `segs` con una máscara de Direct2D
    /// (`PushLayer`), hasta `PopLayer` si da true. Pide una superficie más: es
    /// el respaldo de [`Canvas::layered_in`] (D241).
    fn push_mask(&mut self, segs: &[Seg]) -> bool {
        let Ok(geom) = self.shape(segs, true).and_then(|g| g.cast::<ID2D1Geometry>()) else {
            return false;
        };
        let mut params = D2D1_LAYER_PARAMETERS {
            contentBounds: D2D_RECT_F {
                left: -1.0e7,
                top: -1.0e7,
                right: 1.0e7,
                bottom: 1.0e7,
            },
            geometricMask: ManuallyDrop::new(Some(geom)),
            maskAntialiasMode: D2D1_ANTIALIAS_MODE_PER_PRIMITIVE,
            maskTransform: Matrix3x2::identity(),
            opacity: 1.0,
            opacityBrush: ManuallyDrop::new(None),
            layerOptions: D2D1_LAYER_OPTIONS_NONE,
        };
        unsafe {
            self.rt.PushLayer(&params, None::<&ID2D1Layer>);
            ManuallyDrop::drop(&mut params.geometricMask);
        }
        true
    }

    /// Una línea en el log la primera vez que las capas van por su respaldo:
    /// se repetiría en cada frame de la animación.
    fn layer_failed(&mut self, what: &str, e: &windows::core::Error) {
        if !std::mem::replace(&mut self.layer_warned, true) {
            crate::pwarn!("layers: {what} failed ({e}); falling back whenever it does");
        }
    }

    fn format(&mut self, size: f32, weight: Weight, wrap: bool) -> Result<IDWriteTextFormat> {
        let lang = notchi_core::i18n::lang();
        let key = ((size * 100.0) as u32, weight, wrap, lang);
        if let Some(f) = self.formats.get(&key) {
            return Ok(f.clone());
        }
        let f = unsafe {
            let f = self.kit.text_format(size, weight.dwrite(), lang.locale())?;
            #[cfg(test)]
            if let Some(other) = crate::gpu::TEST_FALLBACK.get() {
                f.cast::<IDWriteTextFormat1>()?
                    .SetFontFallback(&crate::fonts_used::fallback(&self.kit.dwrite, other)?)?;
            }
            f.SetWordWrapping(if wrap {
                DWRITE_WORD_WRAPPING_WRAP
            } else {
                DWRITE_WORD_WRAPPING_NO_WRAP
            })?;
            if !wrap {
                let sign = self.kit.dwrite.CreateEllipsisTrimmingSign(&f)?;
                let trimming = DWRITE_TRIMMING {
                    granularity: DWRITE_TRIMMING_GRANULARITY_CHARACTER,
                    delimiter: 0,
                    delimiterCount: 0,
                };
                f.SetTrimming(&trimming, &sign)?;
            }
            f
        };
        self.formats.insert(key, f.clone());
        Ok(f)
    }

    /// A text layout, reused across frames: at 144 fps re-shaping every
    /// string every frame would be most of the frame's CPU time.
    fn layout(&mut self, s: &str, st: &TextStyle, w: f32, h: f32) -> Result<IDWriteTextLayout> {
        let (w, h) = (w.max(1.0), h.max(1.0));
        let key = LayoutKey {
            size: st.size.to_bits(),
            weight: st.weight,
            wrap: st.wrap,
            align: st.align,
            vcenter: st.vcenter,
            tabular: st.tabular,
            line: st.line.to_bits(),
            fit: !st.user,
            lang: notchi_core::i18n::lang(),
            w: w.to_bits(),
            h: h.to_bits(),
        };
        let frame = self.frame_no;
        if let Some((l, used)) = self.layouts.get_mut(&key).and_then(|t| t.get_mut(s)) {
            *used = frame;
            return Ok(l.clone());
        }
        let fmt = self.format(st.size, st.weight, st.wrap)?;
        let text = wide(s);
        // Once, like everything here: the key already tells one direction
        // from the other (the text, whose it is and the language).
        let rtl = notchi_core::bidi::is_rtl(s, st.user, key.lang.rtl());
        let layout = unsafe {
            let layout = self.kit.dwrite.CreateTextLayout(&text, &fmt, w, h)?;
            if rtl {
                layout.SetReadingDirection(DWRITE_READING_DIRECTION_RIGHT_TO_LEFT)?;
            }
            // For DirectWrite the leading side is where the text begins.
            layout.SetTextAlignment(match (st.align, rtl) {
                (Align::Center, _) => DWRITE_TEXT_ALIGNMENT_CENTER,
                (Align::Start, false) | (Align::End, true) => DWRITE_TEXT_ALIGNMENT_LEADING,
                _ => DWRITE_TEXT_ALIGNMENT_TRAILING,
            })?;
            layout.SetParagraphAlignment(if st.vcenter {
                DWRITE_PARAGRAPH_ALIGNMENT_CENTER
            } else {
                DWRITE_PARAGRAPH_ALIGNMENT_NEAR
            })?;
            set_line_spacing(&layout, st, 1.0);
            if st.tabular && !text.is_empty() {
                let typo = self.kit.dwrite.CreateTypography()?;
                typo.AddFontFeature(DWRITE_FONT_FEATURE {
                    nameTag: DWRITE_FONT_FEATURE_TAG_TABULAR_FIGURES,
                    parameter: 1,
                })?;
                layout.SetTypography(
                    &typo,
                    DWRITE_TEXT_RANGE {
                        startPosition: 0,
                        length: text.len() as u32,
                    },
                )?;
            }
            layout
        };
        let mut layout = layout;
        if !st.user && !shrink(&layout, st, w, h, notchi_core::fit::least(st.size, s)) {
            // Antes de cortarlo, su forma corta, si el idioma la trae (D204).
            // Siempre tiene menos letras: esto se acaba.
            if let Some(short) = notchi_core::i18n::short(s) {
                layout = self.layout(short, st, w, h)?;
            }
        }
        self.layouts.entry(key).or_default().insert(s.to_string(), (layout.clone(), frame));
        self.layout_count += 1;
        Ok(layout)
    }

    fn bitmap_for(&mut self, img: &Image) -> Result<ID2D1Bitmap> {
        self.used_bitmaps.insert(img.id, self.frame_no);
        if let Some(b) = self.bitmaps.get(&img.id) {
            return Ok(b.clone());
        }
        let bmp = unsafe {
            self.main.CreateBitmap(
                D2D_SIZE_U {
                    width: img.width,
                    height: img.height,
                },
                Some(img.pixels.as_ptr() as *const c_void),
                img.width * 4,
                &D2D1_BITMAP_PROPERTIES {
                    pixelFormat: D2D1_PIXEL_FORMAT {
                        format: DXGI_FORMAT_B8G8R8A8_UNORM,
                        alphaMode: D2D1_ALPHA_MODE_PREMULTIPLIED,
                    },
                    dpiX: 96.0,
                    dpiY: 96.0,
                },
            )?
        };
        self.bitmaps.insert(img.id, bmp.clone());
        Ok(bmp)
    }

    /// Build Direct2D geometry from parsed SVG segments.
    pub fn path_geometry(&self, segs: &[Seg], close_fill: bool) -> Result<ID2D1PathGeometry> {
        make_path(&self.kit.d2d, segs, close_fill)
    }

    /// Like [`Gfx::path_geometry`], but the last shapes are kept (O37): the
    /// silhouette, its hit mask and a still arc are the same frame after frame.
    /// Path geometries belong to the factory, not the device: they outlive
    /// the GPU.
    pub fn shape(&mut self, segs: &[Seg], close_fill: bool) -> Result<ID2D1PathGeometry> {
        let d2d = &self.kit.d2d;
        self.shapes.get_or(segs, close_fill, || make_path(d2d, segs, close_fill))
    }

    /// How many shapes the cache holds.
    #[cfg(test)]
    pub fn shapes_kept(&self) -> usize {
        self.shapes.items.len()
    }

    fn icon_geometry(&self, icon: Icon) -> IconGeometry {
        if let Some(g) = self.kit.icons.borrow().get(&icon) {
            return g.clone();
        }
        let mut out = Vec::new();
        for part in icons::parts(icon) {
            match notchi_core::svgpath::parse(part.d) {
                Ok(segs) => match self.path_geometry(&segs, part.fill) {
                    Ok(geo) => out.push((geo, part.fill)),
                    Err(e) => crate::pwarn!("icon {icon:?} geometry failed: {e}"),
                },
                Err(e) => crate::pwarn!("icon {icon:?} path parse failed: {}", e.0),
            }
        }
        let out: IconGeometry = out.into();
        self.kit.icons.borrow_mut().insert(icon, out.clone());
        out
    }
}

fn set_line_spacing(layout: &IDWriteTextLayout, st: &TextStyle, scale: f32) {
    if st.line > 0.0 {
        let h = st.line * st.size * scale;
        let _ = unsafe { layout.SetLineSpacing(DWRITE_LINE_SPACING_METHOD_UNIFORM, h, 0.8 * h) };
    }
}

/// A label that does not fit in `w`×`h` is written smaller (D201): by its
/// width on one line, by its height when it wraps. Once, when its layout is
/// made: the frames after it reuse the layout. Returns whether it fits.
#[inline(never)] // D178: one copy in the exe
fn shrink(layout: &IDWriteTextLayout, st: &TextStyle, w: f32, h: f32, least: f32) -> bool {
    let size = || {
        let mut m = DWRITE_TEXT_METRICS::default();
        let _ = unsafe { layout.GetMetrics(&mut m) };
        if st.wrap {
            m.height
        } else {
            m.widthIncludingTrailingWhitespace
        }
    };
    let all = DWRITE_TEXT_RANGE {
        startPosition: 0,
        length: u32::MAX,
    };
    unsafe {
        // With room to spare, the line says its whole width. Not f32::MAX:
        // a centred line would start so far away that its width is lost.
        if !st.wrap {
            let _ = layout.SetMaxWidth(10_000.0);
        }
        let room = if st.wrap { h } else { w };
        let mut last = size();
        notchi_core::fit::scale(last, room, least, |k| {
            let _ = layout.SetFontSize(st.size * k, all);
            set_line_spacing(layout, st, k);
            last = size();
            last
        });
        if !st.wrap {
            let _ = layout.SetMaxWidth(w);
        }
        notchi_core::fit::fits(last, room)
    }
}

/// A Direct2D path from `segs` (filled and closed with `close_fill`).
fn make_path(d2d: &ID2D1Factory, segs: &[Seg], close_fill: bool) -> Result<ID2D1PathGeometry> {
    unsafe {
        let geo = d2d.CreatePathGeometry()?;
        let sink = geo.Open()?;
        sink.SetFillMode(D2D1_FILL_MODE_WINDING);
        let mut open = false;
        let mut cur = (0.0f32, 0.0f32);
        let begin = if close_fill {
            D2D1_FIGURE_BEGIN_FILLED
        } else {
            D2D1_FIGURE_BEGIN_HOLLOW
        };
        for s in segs {
            match *s {
                Seg::MoveTo(x, y) => {
                    if open {
                        sink.EndFigure(D2D1_FIGURE_END_OPEN);
                    }
                    sink.BeginFigure(pt(x, y), begin);
                    open = true;
                    cur = (x, y);
                }
                Seg::LineTo(x, y) => {
                    if !open {
                        sink.BeginFigure(pt(cur.0, cur.1), begin);
                        open = true;
                    }
                    sink.AddLine(pt(x, y));
                    cur = (x, y);
                }
                Seg::CubicTo(x1, y1, x2, y2, x, y) => {
                    if !open {
                        sink.BeginFigure(pt(cur.0, cur.1), begin);
                        open = true;
                    }
                    sink.AddBezier(&D2D1_BEZIER_SEGMENT {
                        point1: pt(x1, y1),
                        point2: pt(x2, y2),
                        point3: pt(x, y),
                    });
                    cur = (x, y);
                }
                Seg::QuadTo(x1, y1, x, y) => {
                    if !open {
                        sink.BeginFigure(pt(cur.0, cur.1), begin);
                        open = true;
                    }
                    sink.AddQuadraticBezier(&D2D1_QUADRATIC_BEZIER_SEGMENT {
                        point1: pt(x1, y1),
                        point2: pt(x, y),
                    });
                    cur = (x, y);
                }
                Seg::ArcTo(rx, ry, rot, large, sweep, x, y) => {
                    if !open {
                        sink.BeginFigure(pt(cur.0, cur.1), begin);
                        open = true;
                    }
                    // Flatten to Béziers ourselves: native arc support varies
                    // between Direct2D implementations (Wine draws chords).
                    for c in notchi_core::svgpath::arc_to_cubics(cur.0, cur.1, rx, ry, rot, large, sweep, x, y) {
                        sink.AddBezier(&D2D1_BEZIER_SEGMENT {
                            point1: pt(c[0], c[1]),
                            point2: pt(c[2], c[3]),
                            point3: pt(c[4], c[5]),
                        });
                    }
                    cur = (x, y);
                }
                Seg::Close => {
                    if open {
                        sink.EndFigure(D2D1_FIGURE_END_CLOSED);
                        open = false;
                    }
                }
            }
        }
        if open {
            sink.EndFigure(D2D1_FIGURE_END_OPEN);
        }
        sink.Close()?;
        Ok(geo)
    }
}

/// Un texto pintado y su caja en DIP, con el desplazamiento de
/// `Canvas::translate` ya sumado (no la escala). Solo en los tests.
#[cfg(test)]
#[derive(Clone, Debug, PartialEq)]
pub struct Drawn {
    pub text: String,
    pub rect: Rect,
    /// No cabe en su caja: se ve con "…", o le faltan líneas si se parte. En
    /// un rótulo, después de encogerlo.
    pub cut: bool,
    /// A qué parte de su tamaño se pintó (1.0, entero).
    pub scale: f32,
    /// Es del usuario o de Windows ([`TextStyle::user`]).
    pub user: bool,
    pub style: TextStyle,
    /// Dónde se ve su tinta, con la escala y recortada a lo que se enseña.
    pub ink: Rect,
    /// Su caja no tiene ancho o alto: no se pintó.
    pub gone: bool,
    /// Se escribe de derecha a izquierda.
    pub rtl: bool,
    /// Lo que pisa o lo que lo pisa (otro texto, un control, un dibujo), y
    /// dónde.
    pub over: Vec<(String, Rect)>,
}

/// Lo pintado en un frame que puede tapar un texto o quedar debajo de uno.
#[cfg(test)]
enum Seen {
    /// El texto `drawn[i]`.
    Text(usize),
    /// Un control, un icono o una imagen: un rótulo suyo cabe dentro.
    Thing(&'static str, Rect),
    /// Un fondo opaco: lo de antes ya no se ve ahí.
    Cover(Rect),
}

#[cfg(test)]
fn crossing(a: Rect, b: Rect) -> Option<Rect> {
    let (x, y) = (a.x.max(b.x), a.y.max(b.y));
    let r = Rect::new(x, y, a.right().min(b.right()) - x, a.bottom().min(b.bottom()) - y);
    (r.w > 0.0 && r.h > 0.0).then_some(r)
}

#[cfg(test)]
/// Con holgura: el final de una letra (en hindi) puede salirse 1 dp de su
/// ancho.
fn inside(a: Rect, b: Rect) -> bool {
    a.x >= b.x - 1.5 && a.y >= b.y - 0.5 && a.right() <= b.right() + 1.5 && a.bottom() <= b.bottom() + 0.5
}

#[cfg(test)]
impl Gfx {
    /// Los controles, iconos e imágenes del frame, en orden.
    pub fn things(&self) -> impl Iterator<Item = (&'static str, Rect)> + '_ {
        self.seen.iter().filter_map(|s| match s {
            Seen::Thing(what, r) => Some((*what, *r)),
            _ => None,
        })
    }
}

#[cfg(test)]
impl Canvas<'_> {
    /// `r` en el cuerpo entero, con la transformación y el recorte puestos.
    fn on_frame(&self, r: Rect) -> Rect {
        let m = self.save_transform();
        let (a, b) = (r.x * m.M11 + m.M31, r.right() * m.M11 + m.M31);
        let r = Rect::new(a.min(b), r.y * m.M22 + m.M32, (b - a).abs(), r.h * m.M22);
        let none = Rect::new(r.x, r.y, 0.0, 0.0);
        self.g.clips.iter().fold(r, |r, c| crossing(r, *c).unwrap_or(none))
    }

    /// Apunta un control, un icono o una imagen (`what`).
    pub fn saw(&mut self, what: &'static str, r: Rect) {
        if self.alpha > 0.05 {
            let r = self.on_frame(r);
            self.compare(None, r, what);
            self.g.seen.push(Seen::Thing(what, r));
        }
    }

    /// Apunta que lo de `r` no se refleja.
    pub fn stays_upright(&mut self, r: Rect) {
        let r = self.on_frame(r);
        if self.g.upright.last() != Some(&r) {
            self.g.upright.push(r);
        }
    }

    fn saw_cover(&mut self, r: Rect, c: Color) {
        if c.a * self.alpha > 0.9 {
            let r = self.on_frame(r);
            // Un menú apunta su zona antes de pintar su fondo.
            for d in &mut self.g.drawn {
                d.over.retain(|(_, x)| !inside(*x, r));
            }
            self.g.seen.push(Seen::Cover(r));
        }
    }

    /// Mira si `r` (el texto `me` o la cosa `what`) pisa algo de antes que
    /// siga a la vista, y lo apunta en los textos.
    fn compare(&mut self, me: Option<usize>, r: Rect, what: &str) {
        let mut covers: Vec<Rect> = Vec::new();
        for s in self.g.seen.iter().rev() {
            let (other, them) = match s {
                Seen::Cover(c) => {
                    covers.push(*c);
                    continue;
                }
                Seen::Text(i) => (self.g.drawn[*i].ink, Some(*i)),
                Seen::Thing(_, t) => (*t, None),
            };
            let Some(x) = crossing(r, other).filter(|x| x.w > 0.5 && x.h > 0.5) else {
                continue;
            };
            if covers.iter().any(|c| inside(x, *c)) {
                continue;
            }
            match (me, them, s) {
                (Some(a), Some(b), _) => {
                    let name = self.g.drawn[b].text.clone();
                    self.g.drawn[a].over.push((name, x));
                }
                (Some(a), None, Seen::Thing(name, _)) if !inside(r, other) => self.g.drawn[a].over.push(((*name).into(), x)),
                (None, Some(b), _) if !inside(other, r) => self.g.drawn[b].over.push((what.into(), x)),
                _ => {}
            }
        }
    }
}

#[cfg(test)]
impl Gfx {
    /// Cuánto se sale la tinta de `s` por arriba y por abajo de una caja de
    /// `w`×`h` (dp; negativo, lo que le sobra), y el locale de su formato.
    pub fn ink_outside(&mut self, s: &str, st: &TextStyle, w: f32, h: f32) -> (f32, f32, String) {
        let layout = self.layout(s, st, w, h).expect("layout");
        let mut name = [0u16; 85];
        unsafe {
            layout.GetLocaleName(0, &mut name, None).expect("GetLocaleName");
            let o = layout.GetOverhangMetrics().expect("GetOverhangMetrics");
            let n = name.iter().position(|c| *c == 0).unwrap_or(0);
            (o.top, o.bottom, String::from_utf16_lossy(&name[..n]))
        }
    }

    /// Las letras con las que Windows pinta `s` (`fonts_used::of`).
    pub fn fonts_used(&mut self, s: &str, st: &TextStyle) -> crate::fonts_used::Fonts {
        let layout = self.layout(s, st, 1000.0, 100.0).expect("layout");
        crate::fonts_used::of(&self.kit.dwrite, &layout).expect("las letras del texto")
    }

    /// El último frame por software, `surf_w`×`surf_h` píxeles BGRA
    /// premultiplicados, fila a fila de arriba abajo.
    pub fn pixels(&self) -> (i32, i32, Vec<u8>) {
        let (w, h) = (self.surf_w, self.surf_h);
        let mut out = Vec::with_capacity((w * h * 4) as usize);
        for y in 0..h {
            // SAFETY: el DIB mide `cap_w`×`cap_h` ≥ `surf_w`×`surf_h` (set_surface).
            let row = unsafe { std::slice::from_raw_parts(self.soft.bits.add((y * self.soft.cap_w * 4) as usize), (w * 4) as usize) };
            out.extend_from_slice(row);
        }
        (w, h, out)
    }
}

// ---------------------------------------------------------------- Canvas

/// Drawing API used by pages and activities. Coordinates are DIPs.
pub struct Canvas<'a> {
    g: &'a mut Gfx,
    /// Global opacity multiplier applied to everything drawn.
    alpha: f32,
    /// What is drawn now is mirrored (see [`Canvas::turn`]).
    mirrored: bool,
}

/// The mirror about the vertical line at `x`.
fn mirror_about(x: f32) -> Matrix3x2 {
    Matrix3x2 {
        M11: -1.0,
        M31: 2.0 * x,
        ..Matrix3x2::identity()
    }
}

impl<'a> Canvas<'a> {
    /// Si se escribe con una letra que no es la de la interfaz.
    pub fn foreign_font(&self) -> bool {
        self.g.kit.foreign_font()
    }

    /// Con qué familia de letra se mide y se pinta: si cambia, lo medido antes
    /// ya no vale (`Kit::font_turn`).
    pub fn font_turn(&self) -> u32 {
        self.g.font_turn
    }

    /// Draw mirrored about the vertical line at `x` from now on, or upright
    /// again if it already was (right-to-left languages). Boxes, lines and
    /// clips change sides; texts, images, rings and the icons without a
    /// direction land in the mirrored place but read as always. Undo it with
    /// [`Canvas::unturn`]. Use `Ui::facing`, which turns the input too.
    #[inline(never)]
    pub fn turn(&mut self, x: f32) -> Matrix3x2 {
        let prev = self.save_transform();
        self.restore_transform(mirror_about(x) * prev);
        self.mirrored = !self.mirrored;
        prev
    }

    pub fn unturn(&mut self, prev: Matrix3x2) {
        self.restore_transform(prev);
        self.mirrored = !self.mirrored;
    }

    pub fn mirrored(&self) -> bool {
        self.mirrored
    }

    /// Upright for what is centred at `x`, on a mirrored canvas.
    fn upright(&mut self, x: f32) -> Option<Matrix3x2> {
        self.mirrored.then(|| self.turn(x))
    }

    /// This frame draws on the GPU (the window's bitmap is then the hit mask).
    pub fn on_gpu(&self) -> bool {
        self.g.gpu.is_some()
    }

    pub fn alpha(&self) -> f32 {
        self.alpha
    }

    pub fn set_alpha(&mut self, a: f32) {
        self.alpha = a.clamp(0.0, 1.0);
    }

    /// Run `f` with opacity multiplied by `a`.
    pub fn with_alpha<R>(&mut self, a: f32, f: impl FnOnce(&mut Canvas<'a>) -> R) -> R {
        let prev = self.alpha;
        self.alpha = (prev * a).clamp(0.0, 1.0);
        let r = f(self);
        self.alpha = prev;
        r
    }

    fn set_brush(&self, c: Color) {
        let c = self.g.paint(c);
        unsafe { self.g.brush.SetColor(&d2d_color(c.mul_alpha(self.alpha))) };
    }

    fn set_text_brush(&self, c: Color) {
        let c = self.g.paint_text(c);
        unsafe { self.g.brush.SetColor(&d2d_color(c.mul_alpha(self.alpha))) };
    }

    /// The theme's look (how the canvas paints the colours it is given).
    pub fn look(&self) -> &Look {
        &self.g.look
    }

    /// Quita todo lo pintado en este frame.
    pub fn blank(&mut self) {
        // SAFETY: entre `begin` y `end`; lo que cambia en este frame es lo único
        // que tiene algo.
        unsafe { self.g.main.Clear(Some(&CLEAR)) };
    }

    /// Si se pinta sobre un fondo claro, con la tinta oscura.
    pub fn light_ground(&self) -> bool {
        self.g.look.light
    }

    /// Run `f` painting colours exactly as given, outside the theme (Oyen's
    /// own face).
    pub fn unthemed<R>(&mut self, f: impl FnOnce(&mut Canvas<'a>) -> R) -> R {
        let own = self.wear(look::CLASSIC, Accents::default());
        let r = f(self);
        self.wear(own.0, own.1);
        r
    }

    /// Paint with this look from now on; returns the one it had, to put it
    /// back.
    pub fn wear(&mut self, look: Look, accents: Accents) -> (Look, Accents) {
        (
            std::mem::replace(&mut self.g.look, look),
            std::mem::replace(&mut self.g.accents, accents),
        )
    }

    pub fn scale(&self) -> f32 {
        self.g.scale()
    }

    /// Los trazos, sin copiarse en cada página: la llamada no se nota al lado
    /// de la de Direct2D (D178, D195).
    #[inline(never)]
    pub fn fill_rect(&mut self, r: Rect, c: Color) {
        #[cfg(test)]
        self.saw_cover(r, c);
        self.set_brush(c);
        unsafe { self.g.rt.FillRectangle(&rectf(r), &self.g.brush) };
    }

    #[inline(never)]
    pub fn fill_rrect(&mut self, r: Rect, radius: f32, c: Color) {
        #[cfg(test)]
        self.saw_cover(r, c);
        self.set_brush(c);
        let rr = D2D1_ROUNDED_RECT {
            rect: rectf(r),
            radiusX: radius,
            radiusY: radius,
        };
        unsafe { self.g.rt.FillRoundedRectangle(&rr, &self.g.brush) };
    }

    #[inline(never)]
    pub fn stroke_rrect(&mut self, r: Rect, radius: f32, c: Color, width: f32) {
        self.set_brush(c);
        let rr = D2D1_ROUNDED_RECT {
            rect: rectf(r.inset(width / 2.0, width / 2.0)),
            radiusX: radius,
            radiusY: radius,
        };
        unsafe { self.g.rt.DrawRoundedRectangle(&rr, &self.g.brush, width, &self.g.kit.round_stroke) };
    }

    #[inline(never)]
    pub fn fill_circle(&mut self, c: Point, radius: f32, color: Color) {
        self.set_brush(color);
        let e = D2D1_ELLIPSE {
            point: pt(c.x, c.y),
            radiusX: radius,
            radiusY: radius,
        };
        unsafe { self.g.rt.FillEllipse(&e, &self.g.brush) };
    }

    #[inline(never)]
    pub fn stroke_circle(&mut self, c: Point, radius: f32, color: Color, width: f32) {
        self.set_brush(color);
        let e = D2D1_ELLIPSE {
            point: pt(c.x, c.y),
            radiusX: radius,
            radiusY: radius,
        };
        unsafe { self.g.rt.DrawEllipse(&e, &self.g.brush, width, &self.g.kit.round_stroke) };
    }

    #[inline(never)]
    pub fn line(&mut self, a: Point, b: Point, c: Color, width: f32) {
        self.set_brush(c);
        unsafe {
            self.g
                .rt
                .DrawLine(pt(a.x, a.y), pt(b.x, b.y), &self.g.brush, width, &self.g.kit.round_stroke)
        };
    }

    /// Arc clockwise from 12 o'clock: starts at `start` (0..1 of a turn) and
    /// spans `sweep` (0..1). Round caps.
    pub fn arc(&mut self, c: Point, radius: f32, start: f32, sweep: f32, color: Color, width: f32) {
        self.arc_with(c, radius, start, sweep, color, width, true);
    }

    /// `keep`: whether its shape goes to the cache.
    #[allow(clippy::too_many_arguments)] // the ones of `arc`, and one more
    #[inline(never)]
    fn arc_with(&mut self, c: Point, radius: f32, start: f32, sweep: f32, color: Color, width: f32, keep: bool) {
        let sweep = sweep.clamp(0.0, 1.0);
        if sweep <= 0.0005 {
            return;
        }
        if sweep >= 0.9995 {
            self.stroke_circle(c, radius, color, width);
            return;
        }
        let ang = |f: f32| (f * std::f32::consts::TAU) - std::f32::consts::FRAC_PI_2;
        let (a0, a1) = (ang(start), ang(start + sweep));
        let p0 = (c.x + radius * a0.cos(), c.y + radius * a0.sin());
        let p1 = (c.x + radius * a1.cos(), c.y + radius * a1.sin());
        let segs = [
            Seg::MoveTo(p0.0, p0.1),
            Seg::ArcTo(radius, radius, 0.0, sweep > 0.5, true, p1.0, p1.1),
        ];
        let geo = if keep {
            self.g.shape(&segs, false)
        } else {
            self.g.path_geometry(&segs, false)
        };
        if let Ok(geo) = geo {
            // Clocks and rings turn the same way everywhere.
            let prev = self.upright(c.x);
            self.set_brush(color);
            unsafe { self.g.rt.DrawGeometry(&geo, &self.g.brush, width, &self.g.kit.round_stroke) };
            if let Some(m) = prev {
                self.unturn(m);
            }
        }
    }

    /// Progress ring: full track circle plus a progress arc on top.
    pub fn ring(&mut self, c: Point, radius: f32, width: f32, progress: f32, track: Color, fill: Color) {
        self.stroke_circle(c, radius, track, width);
        self.arc(c, radius, 0.0, progress, fill, width);
    }

    /// [`Canvas::ring`] for one that changes with every reading: like
    /// [`Canvas::path_once`], out of the cache.
    pub fn ring_once(&mut self, c: Point, radius: f32, width: f32, progress: f32, track: Color, fill: Color) {
        self.stroke_circle(c, radius, track, width);
        self.arc_with(c, radius, 0.0, progress, fill, width, false);
    }

    /// Fill and/or stroke arbitrary path segments.
    pub fn path(&mut self, segs: &[Seg], fill: Option<Color>, stroke: Option<(Color, f32)>) {
        if let Ok(geo) = self.g.shape(segs, fill.is_some()) {
            self.paint_geometry(&geo, fill, stroke);
        }
    }

    /// Like [`Canvas::path`], for a shape that will not come back: a graph is
    /// another one with every reading, and keeping it would push out of the
    /// cache the ones that do repeat (O37).
    pub fn path_once(&mut self, segs: &[Seg], fill: Option<Color>, stroke: Option<(Color, f32)>) {
        if segs.is_empty() {
            return;
        }
        if let Ok(geo) = self.g.path_geometry(segs, fill.is_some()) {
            self.paint_geometry(&geo, fill, stroke);
        }
    }

    #[inline(never)]
    fn paint_geometry(&mut self, geo: &ID2D1PathGeometry, fill: Option<Color>, stroke: Option<(Color, f32)>) {
        unsafe {
            if let Some(f) = fill {
                self.set_brush(f);
                self.g.rt.FillGeometry(geo, &self.g.brush, None);
            }
            if let Some((c, w)) = stroke {
                self.set_brush(c);
                self.g.rt.DrawGeometry(geo, &self.g.brush, w, &self.g.kit.round_stroke);
            }
        }
    }

    /// The island silhouette: flat top flush with the screen edge, concave
    /// "shoulders" flaring into the top edge and rounded bottom corners.
    /// `body` is the main rectangle; shoulders extend `shoulder` DIPs outside it.
    pub fn notch(&mut self, body: Rect, radius: f32, shoulder: f32, fill: Color, border: Option<Color>) {
        self.path(&notch_segments(body, radius, shoulder), Some(fill), None);
        if let Some(b) = border {
            // Stroke only the sides and bottom: stroking the closing top segment
            // or the shoulders leaves a grey seam against the screen edge.
            let s = shoulder.max(0.0);
            let r = radius.min(body.h).min(body.w / 2.0).max(0.0);
            let (x0, x1, y1) = (body.x, body.right(), body.bottom());
            let top = s.min(body.h);
            let segs = [
                Seg::MoveTo(x0, top),
                Seg::LineTo(x0, (y1 - r).max(top)),
                Seg::ArcTo(r, r, 0.0, false, false, x0 + r, y1),
                Seg::LineTo(x1 - r, y1),
                Seg::ArcTo(r, r, 0.0, false, false, x1, (y1 - r).max(top)),
                Seg::LineTo(x1, top),
            ];
            // El grosor, el de la skin (D180); 0 lo quita.
            let w = self.g.look.border_w;
            if w > 0.0 {
                self.path(&segs, None, Some((b, w)));
            }
        }
    }

    /// El cuerpo del notch con el Esmerilado o el Líquido: el cristal que
    /// [`Gfx::prepare_glass`] dibujó antes del frame sobre `area`. False si no
    /// lo hay (la app pinta entonces el notch con el estilo Ahumado).
    pub fn glass(&mut self, area: Rect) -> bool {
        #[cfg(test)]
        if let Some(img) = self.g.fake_glass.clone() {
            let (Ok(bmp), r) = (self.g.bitmap_for(&img), rectf(area)) else {
                return false;
            };
            let near = D2D1_BITMAP_INTERPOLATION_MODE_NEAREST_NEIGHBOR;
            // SAFETY: entre `begin` y `end`, con un mapa de este mismo destino.
            unsafe { self.g.rt.DrawBitmap(&bmp, Some(&r), self.alpha, near, Some(&r)) };
            return true;
        }
        if !self.g.glass_drawn {
            return false;
        }
        let Some(bmp) = self.g.glass.as_ref().and_then(|x| x.output()).cloned() else {
            return false;
        };
        let r = rectf(area);
        unsafe {
            self.g.rt.DrawBitmap(
                &bmp,
                Some(&r),
                self.alpha,
                D2D1_BITMAP_INTERPOLATION_MODE_NEAREST_NEIGHBOR,
                Some(&r),
            )
        };
        true
    }

    /// El cristal congelado del reposo largo (O23), si es de esta misma zona
    /// (píxeles de la superficie). `waking`: el cuerpo del notch, mientras llega
    /// el cristal vivo; si ya cambió de tamaño, el congelado se le ajusta sin
    /// estirar los bordes (D528). False si no lo hay: la app pinta el ahumado.
    pub fn frozen_glass(&mut self, area_px: RECT, waking: Option<Rect>) -> bool {
        if !self.g.has_frozen_glass(area_px, waking.is_some()) {
            return false;
        }
        let Some(f) = &self.g.frozen_glass else { return false };
        let (img, area, shape) = (f.img.clone(), f.area, f.shape);
        let Ok(bmp) = self.g.bitmap_for(&img) else { return false };
        let s = self.g.scale();
        if let Some(body) = waking.filter(|_| area != area_px) {
            self.stretched_glass(&bmp, &img, area, shape, body);
            return true;
        }
        let r = D2D_RECT_F {
            left: area_px.left as f32 / s,
            top: area_px.top as f32 / s,
            right: area_px.right as f32 / s,
            bottom: area_px.bottom as f32 / s,
        };
        unsafe {
            self.g
                .rt
                .DrawBitmap(&bmp, Some(&r), self.alpha, D2D1_BITMAP_INTERPOLATION_MODE_NEAREST_NEIGHBOR, None)
        };
        true
    }

    /// El cristal `img`, que era de `area` con el cuerpo `was`, en el cuerpo `body`.
    fn stretched_glass(&mut self, bmp: &ID2D1Bitmap, img: &Image, area: RECT, was: (Rect, f32, f32), body: Rect) {
        let s = self.g.scale();
        let (old, radius, shoulder) = was;
        let edge = (radius.max(notchi_core::glass::thickness(old.h).bevel) * s).ceil();
        let along = |len: u32, at: i32, a: (f32, f32), b: (f32, f32), ends| {
            notchi_core::glass::stretch(len as f32, (a.0 * s - at as f32, a.1 * s - at as f32), (b.0 * s, b.1 * s), ends)
        };
        let xs = along(img.width, area.left, (old.x, old.right()), (body.x, body.right()), (edge, edge));
        let top = (shoulder * s).ceil();
        let ys = along(img.height, area.top, (old.y, old.bottom()), (body.y, body.bottom()), (top, edge));
        // SAFETY: entre `begin` y `end`, con un mapa de este mismo destino.
        unsafe {
            let mode = self.g.rt.GetAntialiasMode();
            self.g.rt.SetAntialiasMode(D2D1_ANTIALIAS_MODE_ALIASED);
            for y in ys.iter().filter(|y| y.to.1 > y.to.0) {
                for x in xs.iter().filter(|x| x.to.1 > x.to.0) {
                    let to = D2D_RECT_F {
                        left: x.to.0 / s,
                        top: y.to.0 / s,
                        right: x.to.1 / s,
                        bottom: y.to.1 / s,
                    };
                    let from = D2D_RECT_F {
                        left: x.from.0,
                        top: y.from.0,
                        right: x.from.1,
                        bottom: y.from.1,
                    };
                    self.g
                        .rt
                        .DrawBitmap(bmp, Some(&to), self.alpha, D2D1_BITMAP_INTERPOLATION_MODE_LINEAR, Some(&from));
                }
            }
            self.g.rt.SetAntialiasMode(mode);
        }
    }

    /// Draw text in `r`. Single-line text is ellipsized; see [`TextStyle`].
    pub fn text(&mut self, s: &str, r: Rect, st: &TextStyle) {
        if self.mirrored {
            let prev = self.turn(r.center().x);
            self.text(s, r, &st.align(st.align.swapped()));
            return self.unturn(prev);
        }
        #[cfg(test)]
        if !s.is_empty() {
            let gone = r.w <= 0.0 || r.h <= 0.0;
            let r = Rect::new(r.x, r.y, r.w.max(0.0), r.h.max(0.0));
            let mut m = Matrix3x2::identity();
            unsafe { self.g.rt.GetTransform(&mut m) };
            let layout = self.g.layout(s, st, r.w, r.h).expect("layout");
            let (mut size, mut tm) = (0.0, DWRITE_TEXT_METRICS::default());
            unsafe {
                layout.GetFontSize(0, &mut size, None).expect("GetFontSize");
                layout.GetMetrics(&mut tm).expect("GetMetrics");
            }
            let o = unsafe { layout.GetOverhangMetrics() }.expect("GetOverhangMetrics");
            let ink = Rect::new(r.x - o.left, r.y - o.top, r.w + o.left + o.right, r.h + o.top + o.bottom);
            let ink = if gone || self.alpha <= 0.05 {
                Rect::new(r.x, r.y, 0.0, 0.0)
            } else {
                self.on_frame(ink)
            };
            let scale = size / st.size;
            // Lo que mide de verdad a ese tamaño, no en proporción.
            let mut line = tm;
            if !st.wrap {
                unsafe {
                    layout.SetMaxWidth(10_000.0).expect("SetMaxWidth");
                    layout.GetMetrics(&mut line).expect("GetMetrics");
                    layout.SetMaxWidth(r.w).expect("SetMaxWidth");
                }
            }
            let one_line = line.widthIncludingTrailingWhitespace;
            self.g.drawn.push(Drawn {
                rtl: unsafe { layout.GetReadingDirection() } == DWRITE_READING_DIRECTION_RIGHT_TO_LEFT,
                text: s.to_string(),
                rect: Rect::new(r.x * m.M11 + m.M31, r.y * m.M22 + m.M32, r.w * m.M11, r.h * m.M22),
                cut: if st.wrap {
                    tm.height > r.h + 0.5
                } else {
                    !notchi_core::fit::fits(one_line, r.w)
                },
                scale,
                user: st.user,
                style: *st,
                ink,
                gone,
                over: Vec::new(),
            });
            let me = self.g.drawn.len() - 1;
            self.compare(Some(me), ink, s);
            self.g.seen.push(Seen::Text(me));
        }
        if s.is_empty() || r.w <= 0.0 || r.h <= 0.0 {
            return;
        }
        if let Ok(layout) = self.g.layout(s, st, r.w, r.h) {
            self.set_text_brush(st.color);
            let mut opts = D2D1_DRAW_TEXT_OPTIONS_NONE;
            // The user's emoji in their colours (D249); a label's signs keep
            // the ink of the theme.
            if st.user && notchi_core::fit::has_emoji(s) {
                opts |= D2D1_DRAW_TEXT_OPTIONS_ENABLE_COLOR_FONT;
                self.emoji(&layout, r, self.g.paint_text(st.color).mul_alpha(self.alpha), opts);
            } else {
                unsafe { self.g.rt.DrawTextLayout(pt(r.x, r.y), &layout, &self.g.brush, opts) };
            }
        }
    }

    /// A text with emoji. Their colours ignore the alpha of the brush: when
    /// there is some, a layer fades the whole text.
    #[inline(never)] // D178
    fn emoji(&mut self, layout: &IDWriteTextLayout, r: Rect, c: Color, opts: D2D1_DRAW_TEXT_OPTIONS) {
        let faded = c.a < 0.999;
        unsafe {
            if faded {
                let whole = 1.0e7;
                self.g.brush.SetColor(&d2d_color(c.with_alpha(1.0)));
                self.g.rt.PushLayer(
                    &D2D1_LAYER_PARAMETERS {
                        contentBounds: D2D_RECT_F {
                            left: -whole,
                            top: -whole,
                            right: whole,
                            bottom: whole,
                        },
                        geometricMask: ManuallyDrop::new(None),
                        maskAntialiasMode: D2D1_ANTIALIAS_MODE_PER_PRIMITIVE,
                        maskTransform: Matrix3x2::identity(),
                        opacity: c.a,
                        opacityBrush: ManuallyDrop::new(None),
                        layerOptions: D2D1_LAYER_OPTIONS_NONE,
                    },
                    None::<&ID2D1Layer>,
                );
            }
            self.g.rt.DrawTextLayout(pt(r.x, r.y), layout, &self.g.brush, opts);
            if faded {
                self.g.rt.PopLayer();
            }
        }
    }

    /// One line of text wider than `r`, seen through it from `from` DIP past
    /// its beginning, which is on the side it is read from (D248).
    #[inline(never)] // D178
    pub fn text_from(&mut self, s: &str, r: Rect, st: &TextStyle, from: f32) {
        if self.mirrored {
            let prev = self.turn(r.center().x);
            self.text_from(s, r, st, from);
            return self.unturn(prev);
        }
        let w = self.measure(s, st, 10_000.0).0.ceil() + 1.0;
        let (x, side) = if notchi_core::bidi::is_rtl(s, st.user, notchi_core::i18n::lang().rtl()) {
            (r.right() - w + from, Align::End)
        } else {
            (r.x - from, Align::Start)
        };
        // Only its sides: the marks of some scripts stick out above and below.
        self.clip(Rect::new(r.x, r.y - r.h / 2.0, r.w, r.h * 2.0));
        self.text(s, Rect::new(x, r.y, w, r.h), &st.align(side));
        self.unclip();
    }

    /// Whether a one-line label can be read whole in `w`, shrunk if need be.
    pub fn fits(&mut self, s: &str, st: &TextStyle, w: f32) -> bool {
        use notchi_core::fit::{fits, least};
        fits(self.measure(s, st, 10_000.0).0 * least(st.size, s), w)
    }

    /// Measure text: (width, height) in DIPs, laid out within `max_w`, at its
    /// natural size (never shrunk).
    pub fn measure(&mut self, s: &str, st: &TextStyle, max_w: f32) -> (f32, f32) {
        let mut st = *st;
        (st.align, st.user) = (Align::Start, true);
        match self.g.layout(s, &st, max_w.max(1.0), 10_000.0) {
            Ok(layout) => unsafe {
                let mut m = DWRITE_TEXT_METRICS::default();
                if layout.GetMetrics(&mut m).is_ok() {
                    (m.widthIncludingTrailingWhitespace, m.height)
                } else {
                    (0.0, st.size * 1.3)
                }
            },
            Err(_) => (0.0, st.size * 1.3),
        }
    }

    /// La x de cada frontera de carácter de `s` en una línea (uno más que
    /// caracteres; `[0.0]` si está vacío), dónde se ve cada carácter (su
    /// principio y su ancho) y si se escribe de derecha a izquierda: dónde va
    /// el cursor, qué tapa la selección y qué carácter hay bajo el ratón en un
    /// campo de texto. Lo de más a la izquierda está en 0. Un solo layout y
    /// una consulta por frontera; el borde final es el trailing del último
    /// carácter.
    pub fn char_stops(&mut self, s: &str, st: &TextStyle) -> (Vec<f32>, Vec<(f32, f32)>, bool) {
        const ROOM: f32 = 100_000.0;
        let bounds = notchi_core::textedit::utf16_boundaries(s);
        let n = bounds.len();
        let rtl = notchi_core::bidi::is_rtl(s, true, false);
        let mut st = *st;
        // Pegado al lado por el que empieza: los espacios del final caen
        // dentro, en los dos sentidos.
        (st.align, st.user) = (if rtl { Align::End } else { Align::Start }, true);
        let layout = if n > 1 { self.g.layout(s, &st, ROOM, 10_000.0).ok() } else { None };
        let Some(layout) = layout else {
            return (vec![0.0; n], vec![(0.0, 0.0); n - 1], rtl);
        };
        let mut stops = Vec::with_capacity(n);
        let mut boxes = Vec::with_capacity(n - 1);
        for i in 0..n {
            let (pos, trailing) = if i + 1 == n { (bounds[i - 1], true) } else { (bounds[i], false) };
            let (mut x, mut y) = (0.0f32, 0.0f32);
            let mut m = DWRITE_HIT_TEST_METRICS::default();
            if unsafe { layout.HitTestTextPosition(pos, BOOL::from(trailing), &mut x, &mut y, &mut m) }.is_err() {
                x = stops.last().copied().unwrap_or(0.0);
                m.left = x;
            }
            stops.push(x);
            if !trailing {
                boxes.push((m.left, m.width));
            }
        }
        if rtl {
            let left = boxes.iter().map(|b| b.0).fold(ROOM, f32::min);
            stops.iter_mut().for_each(|x| *x -= left);
            boxes.iter_mut().for_each(|b| b.0 -= left);
        }
        (stops, boxes, rtl)
    }

    /// El largo en UTF-16 de cada grupo de DirectWrite de `s` en una línea
    /// (`GetClusterMetrics`): un emoji compuesto es un grupo; cada letra de
    /// un texto de derecha a izquierda, el suyo (D71, D76). Vacío si falla.
    pub fn text_clusters(&mut self, s: &str, st: &TextStyle) -> Vec<u16> {
        if s.is_empty() {
            return Vec::new();
        }
        let mut st = *st;
        (st.align, st.user) = (Align::Start, true);
        let Ok(layout) = self.g.layout(s, &st, 100_000.0, 10_000.0) else {
            return Vec::new();
        };
        // Nunca hay más grupos que unidades UTF-16.
        let mut metrics = vec![DWRITE_CLUSTER_METRICS::default(); s.encode_utf16().count()];
        let mut count = 0u32;
        if unsafe { layout.GetClusterMetrics(Some(&mut metrics), &mut count) }.is_err() {
            return Vec::new();
        }
        metrics.truncate(count as usize);
        metrics.iter().map(|m| m.length).collect()
    }

    /// Draw an image cover-fitted into `r` with rounded corners.
    pub fn image(&mut self, img: &Image, r: Rect, radius: f32) {
        if img.width == 0 || img.height == 0 || r.w <= 0.0 || r.h <= 0.0 {
            return;
        }
        #[cfg(test)]
        self.saw("una imagen", r);
        let Ok(bmp) = self.g.bitmap_for(img) else { return };
        let prev = self.upright(r.center().x);
        unsafe {
            let props = D2D1_BITMAP_BRUSH_PROPERTIES {
                extendModeX: D2D1_EXTEND_MODE_CLAMP,
                extendModeY: D2D1_EXTEND_MODE_CLAMP,
                interpolationMode: D2D1_BITMAP_INTERPOLATION_MODE_LINEAR,
            };
            if let Ok(brush) = self.g.rt.CreateBitmapBrush(&bmp, Some(&props), None) {
                // Bitmaps are created at 96 DPI so their DIP size equals pixel size.
                let (iw, ih) = (img.width as f32, img.height as f32);
                let s = (r.w / iw).max(r.h / ih);
                let (dw, dh) = (iw * s, ih * s);
                let ox = r.x + (r.w - dw) / 2.0;
                let oy = r.y + (r.h - dh) / 2.0;
                brush.SetTransform(&Matrix3x2 {
                    M11: s,
                    M12: 0.0,
                    M21: 0.0,
                    M22: s,
                    M31: ox,
                    M32: oy,
                });
                brush.SetOpacity(self.alpha);
                let rr = D2D1_ROUNDED_RECT {
                    rect: rectf(r),
                    radiusX: radius,
                    radiusY: radius,
                };
                self.g.rt.FillRoundedRectangle(&rr, &brush);
            }
        }
        if let Some(m) = prev {
            self.unturn(m);
        }
    }

    /// Draw a vector icon (24×24 design grid) scaled into `r`.
    pub fn icon(&mut self, icon: Icon, r: Rect, color: Color) {
        let geoms = self.g.icon_geometry(icon);
        if geoms.is_empty() {
            return;
        }
        #[cfg(test)]
        self.saw("un icono", r);
        let s = r.w.min(r.h) / 24.0;
        let ox = r.x + (r.w - 24.0 * s) / 2.0;
        let oy = r.y + (r.h - 24.0 * s) / 2.0;
        // One that points somewhere turns with the page; the others don't.
        let turned = if icon.directional() { None } else { self.upright(r.center().x) };
        // Icons are glyphs: they take a coloured label's shade, not a fill's.
        self.set_text_brush(color);
        unsafe {
            let mut prev = Matrix3x2::identity();
            self.g.rt.GetTransform(&mut prev);
            let m = Matrix3x2 {
                M11: s,
                M12: 0.0,
                M21: 0.0,
                M22: s,
                M31: ox,
                M32: oy,
            };
            self.g.rt.SetTransform(&(m * prev));
            for (geo, fill) in geoms.iter() {
                if *fill {
                    self.g.rt.FillGeometry(geo, &self.g.brush, None);
                } else {
                    self.g.rt.DrawGeometry(geo, &self.g.brush, icons::STROKE, &self.g.kit.round_stroke);
                }
            }
            self.g.rt.SetTransform(&prev);
        }
        if let Some(m) = turned {
            self.unturn(m);
        }
    }

    /// Clip subsequent drawing to `r` until [`Canvas::unclip`].
    pub fn clip(&mut self, r: Rect) {
        #[cfg(test)]
        {
            let r = self.on_frame(r);
            self.g.clips.push(r);
        }
        unsafe { self.g.rt.PushAxisAlignedClip(&rectf(r), D2D1_ANTIALIAS_MODE_PER_PRIMITIVE) };
    }

    pub fn unclip(&mut self) {
        #[cfg(test)]
        self.g.clips.pop();
        unsafe { self.g.rt.PopAxisAlignedClip() };
    }

    /// The current transform (pair with [`Canvas::restore_transform`]).
    pub fn save_transform(&self) -> Matrix3x2 {
        let mut m = Matrix3x2::identity();
        unsafe { self.g.rt.GetTransform(&mut m) };
        m
    }

    pub fn restore_transform(&mut self, m: Matrix3x2) {
        unsafe { self.g.rt.SetTransform(&m) };
    }

    /// Scale subsequent drawing by `s` about point `p` (on top of the current transform).
    pub fn scale_about(&mut self, p: Point, s: f32) {
        let prev = self.save_transform();
        let m = Matrix3x2 {
            M11: s,
            M12: 0.0,
            M21: 0.0,
            M22: s,
            M31: p.x * (1.0 - s),
            M32: p.y * (1.0 - s),
        };
        unsafe { self.g.rt.SetTransform(&(m * prev)) };
    }

    /// Draw `f` into an offscreen layer covering `bounds`, then composite the
    /// layer at opacity `alpha`, moved by `xf` (on top of the current
    /// transform). The group fades as one image (overlapping parts don't
    /// show through each other) and its text is rasterised once at rest
    /// size, so it glides while it scales instead of re-hinting every frame.
    /// `f` always runs, even when the layer ends up invisible, so hit regions
    /// and animation state stay continuous.
    #[cfg(test)]
    pub fn layered<R>(&mut self, bounds: Rect, alpha: f32, xf: Matrix3x2, f: impl FnOnce(&mut Canvas<'a>) -> R) -> R {
        self.layered_in(None, bounds, alpha, xf, f)
    }

    /// [`Canvas::layered`], recortada a la silueta `outline`, con sus bordes
    /// suavizados: la silueta se rellena con la capa. Una máscara de Direct2D
    /// (`PushLayer`) hace lo mismo con una superficie más, y eran 3,75 MB de
    /// GPU que el controlador no devuelve (D241).
    pub fn layered_in<R>(
        &mut self,
        outline: Option<&[Seg]>,
        bounds: Rect,
        alpha: f32,
        xf: Matrix3x2,
        f: impl FnOnce(&mut Canvas<'a>) -> R,
    ) -> R {
        let s = self.scale().max(0.1);
        // Whole pixels: with an identity `xf` the layer lands 1:1 on the frame.
        let (x0, y0) = ((bounds.x * s).floor() / s, (bounds.y * s).floor() / s);
        let (x1, y1) = ((bounds.right() * s).ceil() / s, (bounds.bottom() * s).ceil() / s);
        let b = rectf(Rect::new(x0, y0, (x1 - x0).max(0.0), (y1 - y0).max(0.0)));
        let made = self.g.layer().and_then(|l| Ok((l.cast::<ID2D1RenderTarget>()?, l)));
        let (layer_rt, layer) = match made {
            Ok(l) => l,
            Err(e) => {
                // No offscreen target: per-primitive opacity, live transform.
                self.g.layer_failed("offscreen surface", &e);
                let masked = outline.is_some_and(|o| self.g.push_mask(o));
                let prev = self.save_transform();
                unsafe { self.g.rt.SetTransform(&(xf * prev)) };
                let r = self.with_alpha(alpha, f);
                self.restore_transform(prev);
                if masked {
                    unsafe { self.g.rt.PopLayer() };
                }
                return r;
            }
        };
        unsafe {
            layer_rt.BeginDraw();
            layer_rt.SetTransform(&Matrix3x2::identity());
            if outline.is_some() {
                // La silueta puede salirse de `b`: ahí, nada.
                layer_rt.Clear(Some(&CLEAR));
            }
            layer_rt.PushAxisAlignedClip(&b, D2D1_ANTIALIAS_MODE_ALIASED);
            layer_rt.Clear(Some(&CLEAR));
        }
        self.g.layers_open += 1;
        let outer = std::mem::replace(&mut self.g.rt, layer_rt.clone());
        let outer_alpha = self.alpha;
        self.alpha = 1.0;
        let r = f(self);
        self.alpha = outer_alpha;
        self.g.rt = outer;
        self.g.layers_open -= 1;
        unsafe {
            layer_rt.PopAxisAlignedClip();
            let drawn = layer_rt.EndDraw(None, None).is_ok();
            let a = (alpha * outer_alpha).clamp(0.0, 1.0);
            if drawn && a > 0.002 {
                if let Ok(bmp) = layer.GetBitmap() {
                    let fill = match outline.map(|o| self.g.layer_fill(o, &bmp, a, xf)) {
                        Some(Ok(fill)) => Some(fill),
                        Some(Err(e)) => {
                            self.g.layer_failed("filling the outline", &e);
                            None
                        }
                        None => None,
                    };
                    if let Some((shape, brush)) = fill {
                        self.g.rt.FillGeometry(&shape, &brush, None);
                    } else {
                        let masked = outline.is_some_and(|o| self.g.push_mask(o));
                        let prev = self.save_transform();
                        self.g.rt.SetTransform(&(xf * prev));
                        self.g
                            .rt
                            .DrawBitmap(&bmp, Some(&b), a, D2D1_BITMAP_INTERPOLATION_MODE_LINEAR, Some(&b));
                        self.g.rt.SetTransform(&prev);
                        if masked {
                            self.g.rt.PopLayer();
                        }
                    }
                    // Que se componga ya: la siguiente capa pinta en esta
                    // misma superficie (D241). Es por si acaso: sin él, los
                    // tests dan lo mismo por software y con WARP.
                    if let Err(e) = self.g.rt.Flush(None, None) {
                        self.g.flush_error.get_or_insert(e);
                    }
                }
            }
        }
        r
    }
}

/// The island outline as path segments (flat top, concave shoulders, rounded bottom).
pub fn notch_segments(body: Rect, radius: f32, shoulder: f32) -> Vec<Seg> {
    let s = shoulder.max(0.0);
    let r = radius.min(body.h).min(body.w / 2.0).max(0.0);
    let (x0, x1, y1) = (body.x, body.right(), body.bottom());
    let mut segs = vec![Seg::MoveTo(x0 - s, 0.0)];
    if s > 0.0 {
        segs.push(Seg::ArcTo(s, s, 0.0, false, true, x0, s.min(body.h)));
    }
    segs.push(Seg::LineTo(x0, (y1 - r).max(0.0)));
    segs.push(Seg::ArcTo(r, r, 0.0, false, false, x0 + r, y1));
    segs.push(Seg::LineTo(x1 - r, y1));
    segs.push(Seg::ArcTo(r, r, 0.0, false, false, x1, (y1 - r).max(0.0)));
    segs.push(Seg::LineTo(x1, s.min(body.h)));
    if s > 0.0 {
        segs.push(Seg::ArcTo(s, s, 0.0, false, true, x1 + s, 0.0));
    }
    segs.push(Seg::Close);
    segs
}

/// The last [`ShapeCache::MAX`] shapes by their segments and fill, the most
/// recently used last (O37).
struct ShapeCache<G> {
    items: Vec<(Vec<Seg>, bool, G)>,
}

impl<G> Default for ShapeCache<G> {
    fn default() -> Self {
        Self { items: Vec::new() }
    }
}

impl<G: Clone> ShapeCache<G> {
    const MAX: usize = 12;

    fn get_or(&mut self, segs: &[Seg], fill: bool, make: impl FnOnce() -> Result<G>) -> Result<G> {
        if let Some(i) = self.items.iter().position(|(s, f, _)| *f == fill && s == segs) {
            let item = self.items.remove(i);
            let g = item.2.clone();
            self.items.push(item);
            return Ok(g);
        }
        let g = make()?;
        if self.items.len() >= Self::MAX {
            self.items.remove(0);
        }
        self.items.push((segs.to_vec(), fill, g.clone()));
        Ok(g)
    }
}

/// Un `Gfx` que pinta con Direct2D sobre Direct3D, como con la GPU, en una
/// imagen fuera de pantalla: el rasterizador de Microsoft (WARP), que da los
/// mismos píxeles en cualquier PC. Sin ventana, para los tests.
#[cfg(test)]
pub struct OnD3d {
    pub g: Gfx,
    dc: ID2D1DeviceContext,
    target: ID2D1Bitmap1,
    read: ID2D1Bitmap1,
}

#[cfg(test)]
impl OnD3d {
    pub fn new(w: i32, h: i32, dpi: f32) -> Self {
        use windows::Win32::Foundation::HMODULE;
        use windows::Win32::Graphics::Direct3D::*;
        use windows::Win32::Graphics::Direct3D11::*;
        let mut g = Gfx::software(dpi, HWND::default()).expect("Direct2D");
        g.set_surface(w, h).expect("DIB");
        let made = || -> Result<_> {
            let mut dev = None;
            unsafe {
                D3D11CreateDevice(
                    None,
                    D3D_DRIVER_TYPE_WARP,
                    HMODULE::default(),
                    D3D11_CREATE_DEVICE_BGRA_SUPPORT,
                    None,
                    D3D11_SDK_VERSION,
                    Some(&mut dev),
                    None,
                    None,
                )?;
                let dxgi: IDXGIDevice = dev.expect("D3D11").cast()?;
                let d2d: ID2D1Factory1 = g.kit.d2d.cast()?;
                let dc = d2d.CreateDevice(&dxgi)?.CreateDeviceContext(D2D1_DEVICE_CONTEXT_OPTIONS_NONE)?;
                let size = D2D_SIZE_U {
                    width: w as u32,
                    height: h as u32,
                };
                let bitmap = |options| {
                    let props = D2D1_BITMAP_PROPERTIES1 {
                        pixelFormat: PREMUL_BGRA,
                        dpiX: dpi,
                        dpiY: dpi,
                        bitmapOptions: options,
                        colorContext: ManuallyDrop::new(None),
                    };
                    dc.CreateBitmap(size, None, 0, &props)
                };
                let target = bitmap(D2D1_BITMAP_OPTIONS_TARGET)?;
                let read = bitmap(D2D1_BITMAP_OPTIONS_CPU_READ | D2D1_BITMAP_OPTIONS_CANNOT_DRAW)?;
                dc.SetTarget(&target);
                dc.SetDpi(dpi, dpi);
                Ok((dc, target, read))
            }
        };
        let (dc, target, read) = made().expect("WARP");
        g.use_main(dc.cast().expect("render target")).expect("pinceles");
        OnD3d { g, dc, target, read }
    }

    /// Los píxeles del frame que pinta `draw`, con su `begin` y su `end`.
    pub fn frame(&mut self, draw: impl FnOnce(&mut Gfx)) -> Vec<u8> {
        let (w, h) = (self.g.surf_w as usize, self.g.surf_h as usize);
        self.g.soft_full = true;
        unsafe { self.dc.BeginDraw() };
        draw(&mut self.g);
        let read = || -> Result<Vec<u8>> {
            unsafe {
                // `begin` lo abrió también, porque no hay `GpuTarget`.
                self.g.soft.rt.EndDraw(None, None)?;
                self.read.CopyFromBitmap(None, &self.target, None)?;
                let map = self.read.Map(D2D1_MAP_OPTIONS_READ)?;
                let mut out = Vec::with_capacity(w * h * 4);
                for y in 0..h {
                    // SAFETY: el mapa tiene `h` filas de `pitch` ≥ `w * 4` bytes.
                    out.extend_from_slice(std::slice::from_raw_parts(map.bits.add(y * map.pitch as usize), w * 4));
                }
                self.read.Unmap()?;
                Ok(out)
            }
        };
        read().expect("leer el frame")
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use windows::core::w;

    #[test]
    fn a_shape_is_made_once_while_it_stays_the_same() {
        let mut c = ShapeCache::default();
        let mut made = 0u32;
        let a = [Seg::MoveTo(0.0, 0.0), Seg::LineTo(1.0, 1.0)];
        let b = [Seg::MoveTo(0.0, 0.0), Seg::LineTo(2.0, 1.0)];
        let mut get = |c: &mut ShapeCache<u32>, segs: &[Seg], fill: bool| {
            c.get_or(segs, fill, || {
                made += 1;
                Ok(made)
            })
            .unwrap()
        };
        assert_eq!(get(&mut c, &a, true), 1);
        assert_eq!(get(&mut c, &a, true), 1);
        assert_eq!(get(&mut c, &a, false), 2, "otro relleno, otra forma");
        assert_eq!(get(&mut c, &b, true), 3);
        for i in 0..ShapeCache::<u32>::MAX {
            get(&mut c, &[Seg::MoveTo(i as f32, 9.0)], true);
        }
        assert_eq!(get(&mut c, &a, true), 4 + ShapeCache::<u32>::MAX as u32, "la más vieja salió");
    }

    fn pt(x: f32, y: f32) -> Point {
        Point::new(x, y)
    }

    /// Un frame del notch cerrado con música: solo se repinta `dirty`.
    fn closed_frame(g: &mut Gfx, i: u32) {
        let dirty = RECT {
            left: 0,
            top: 0,
            right: 180,
            bottom: 32,
        };
        let mut c = g.begin(dirty).unwrap();
        c.fill_rrect(Rect::new(10.0, 0.0, 150.0, 30.0), 12.0, Color::black(1.0));
        c.text(
            &format!("12:3{}", i % 10),
            Rect::new(50.0, 0.0, 60.0, 30.0),
            &TextStyle::headline().center(),
        );
        let h = 4.0 + (i * 3 % 11) as f32;
        c.fill_rrect(Rect::new(130.0, 15.0 - h / 2.0, 2.2, h), 1.1, Color::white(0.95));
        drop(c);
        g.end().unwrap();
        // Lo que `push` deja apuntado al presentar.
        g.soft_full = false;
    }

    #[test]
    fn software_frames_keep_the_bound_surface() {
        // Volver a enlazar el DIB era en torno al 45 % de cada frame del
        // ecualizador (D240).
        let mut g = Gfx::software(96.0, HWND::default()).unwrap();
        g.set_surface(614, 159).unwrap();
        for i in 0..20 {
            closed_frame(&mut g, i);
        }
        assert_eq!(g.soft.binds, 1, "un enlace por superficie, no por frame");
        // Se ve lo mismo que en una superficie recién hecha.
        assert!(g.pixels() == fresh_closed_frame(614, 159, 19));

        // Otro tamaño (el planificador, D62) sí enlaza de nuevo; también el
        // que cabe en el mismo DIB.
        g.set_surface(600, 150).unwrap();
        closed_frame(&mut g, 3);
        assert_eq!(g.soft.binds, 2);
        g.set_surface(1000, 520).unwrap();
        closed_frame(&mut g, 4);
        assert_eq!(g.soft.binds, 3);
        assert!(g.pixels() == fresh_closed_frame(1000, 520, 4));
    }

    #[test]
    fn another_font_makes_the_texts_again_and_hoards_nothing() {
        let mut g = Gfx::software(96.0, HWND::default()).unwrap();
        g.set_surface(614, 159).unwrap();
        closed_frame(&mut g, 1);
        let stock = g.pixels();
        let held = |g: &Gfx| (g.formats.len(), g.layouts.len(), g.layout_count);
        let one = held(&g);
        // Una que no está instalada: la de siempre, y nada que rehacer.
        assert!(!g.kit.set_family(Some("Notchi No Existe")));
        assert_eq!(g.kit.font_turn(), 0);
        for _ in 0..10 {
            assert!(g.kit.set_family(Some("Courier New")));
            closed_frame(&mut g, 1);
            assert!(g.pixels() != stock);
            assert_eq!(held(&g), one, "lo de la letra de antes se suelta");
            assert!(g.kit.set_family(None));
            closed_frame(&mut g, 1);
            assert!(g.pixels() == stock);
            assert_eq!(held(&g), one);
        }
        // La misma otra vez no rehace nada.
        let turn = g.kit.font_turn();
        g.kit.set_family(None);
        assert_eq!(g.kit.font_turn(), turn);
    }

    /// El frame `i` del notch cerrado en una superficie recién hecha.
    fn fresh_closed_frame(w: i32, h: i32, i: u32) -> (i32, i32, Vec<u8>) {
        let mut g = Gfx::software(96.0, HWND::default()).unwrap();
        g.set_surface(w, h).unwrap();
        closed_frame(&mut g, i);
        g.pixels()
    }

    #[test]
    fn a_failed_frame_binds_the_surface_again() {
        // Tras un fallo de `EndDraw` no se da por bueno lo enlazado (D240).
        let mut g = Gfx::software(96.0, HWND::default()).unwrap();
        g.set_surface(614, 159).unwrap();
        closed_frame(&mut g, 1);
        let c = g.begin(RECT::default()).unwrap();
        // Quitar un recorte que nadie puso.
        unsafe { c.g.rt.PopAxisAlignedClip() };
        drop(c);
        assert!(g.end().is_err());
        assert_eq!(g.soft.binds, 1);
        closed_frame(&mut g, 2);
        assert_eq!(g.soft.binds, 2);
        assert!(g.pixels() == fresh_closed_frame(614, 159, 2));
    }

    /// Una ventana por capas que no se enseña.
    struct Hidden(HWND);

    impl Hidden {
        fn new() -> Self {
            use windows::Win32::UI::WindowsAndMessaging::*;
            let style = WS_EX_LAYERED | WS_EX_TOOLWINDOW | WS_EX_NOACTIVATE;
            Hidden(unsafe { CreateWindowExW(style, w!("STATIC"), w!(""), WS_POPUP, 0, 0, 1, 1, None, None, None, None) }.expect("ventana"))
        }
    }

    impl Drop for Hidden {
        fn drop(&mut self) {
            unsafe {
                let _ = windows::Win32::UI::WindowsAndMessaging::DestroyWindow(self.0);
            }
        }
    }

    #[test]
    fn the_software_frame_after_the_gpu_is_whole() {
        // Con la GPU, el DIB lleva la máscara de clics (`push_hit_mask`) y se
        // borra al colocar la ventana visual (`push_clear`). Al soltarla, el
        // primer frame por software no puede arrastrar ni la máscara ni lo que
        // Direct2D tenía de antes (D240).
        let (island, visual) = (Hidden::new(), Hidden::new());
        let mut g = Gfx::software(96.0, island.0).unwrap();
        g.set_surface(614, 159).unwrap();
        closed_frame(&mut g, 1);
        let mask = |w: f32| HitMask {
            rect: Some(Rect::new(200.0, 0.0, w, 100.0)),
            notch: None,
        };
        let alpha = |g: &Gfx, x: usize, y: usize| g.pixels().2[(y * 614 + x) * 4 + 3];
        assert_ne!(alpha(&g, 80, 15), 0, "el notch cerrado");

        unsafe { g.soft.push_clear(visual.0, 0, 0, 614, 159) }.unwrap();
        assert_eq!(g.soft.bound, None, "se escribió en el DIB sin Direct2D");
        // Solo cambia lo que cubre la máscara: lo demás sigue borrado.
        let (one, two) = (mask(100.0), mask(150.0));
        g.push_hit_mask(0, 0, &one, Some(&one)).unwrap();
        assert_eq!(g.soft.binds, 2);
        assert_eq!((alpha(&g, 80, 15), alpha(&g, 250, 50)), (0, 1), "ni rastro del notch cerrado");
        g.push_hit_mask(0, 0, &two, Some(&one)).unwrap();
        assert_eq!(g.soft.binds, 2, "la máscara también aprovecha lo enlazado");
        assert_eq!(alpha(&g, 330, 50), 1);

        g.drop_gpu();
        closed_frame(&mut g, 2);
        assert_eq!(g.soft.binds, 2);
        assert!(g.pixels() == fresh_closed_frame(614, 159, 2));
    }

    impl Hidden {
        /// Si le ha llegado el aviso de la GPU; lo quita de la cola.
        fn told(&self) -> bool {
            use windows::Win32::UI::WindowsAndMessaging::{PeekMessageW, MSG, PM_REMOVE};
            let ready = crate::events::WM_APP_GPU_READY;
            unsafe { PeekMessageW(&mut MSG::default(), self.0, ready, ready, PM_REMOVE) }.as_bool()
        }

        fn wait_for_the_device(&self) {
            let until = std::time::Instant::now() + std::time::Duration::from_secs(20);
            while !self.told() {
                assert!(std::time::Instant::now() < until, "no llegó ningún aviso");
                std::thread::sleep(std::time::Duration::from_millis(5));
            }
        }
    }

    /// Un notch con sus dos ventanas, que no se enseñan.
    struct TestNotch {
        g: Gfx,
        island: Hidden,
        visual: Hidden,
    }

    impl TestNotch {
        fn new(gpu: &Rc<GpuShared>) -> Self {
            let (island, visual) = (Hidden::new(), Hidden::new());
            let mut g = Gfx::new(96.0, island.0, gpu).unwrap();
            g.visual = Some(visual.0);
            g.set_surface(614, 159).unwrap();
            Self { g, island, visual }
        }

        fn device(&self) -> &Rc<Device> {
            &self.g.gpu.as_ref().expect("con la GPU").dev
        }
    }

    #[test]
    fn the_device_is_announced_to_the_window_that_listens() {
        // El aviso del hilo `notchi-gpu` iba a la ventana del notch, que no lo
        // atiende: el dispositivo esperaba al siguiente frame que hubiera (A40).
        let helper = Hidden::new();
        let gpu = GpuShared::new(helper.0).unwrap();
        let mut n = TestNotch::new(&gpu);
        n.g.wake();
        n.g.ensure_gpu();
        assert!(!n.g.gpu_active() && n.g.gpu_news(), "lo espera, y pinta por software");
        helper.wait_for_the_device();
        assert!(!n.island.told(), "el aviso fue a la ventana del notch");
        assert!(gpu.device().is_some(), "avisa con el dispositivo ya entregado");
    }

    #[test]
    fn nothing_asks_for_the_device_until_a_notch_wakes() {
        // El arranque (O5): un frame de un notch quieto no lo crea.
        let helper = Hidden::new();
        let gpu = GpuShared::new(helper.0).unwrap();
        let mut n = TestNotch::new(&gpu);
        closed_frame(&mut n.g, 1);
        assert!(!gpu.touched() && !n.g.gpu_news());
        // Y Configuración y los bancos no lo crean nunca, ni comparten nada.
        let mut soft = Gfx::software(96.0, HWND::default()).unwrap();
        soft.set_surface(614, 159).unwrap();
        soft.wake();
        closed_frame(&mut soft, 1);
        assert!(soft.shared.is_none() && !soft.wants_gpu() && !soft.gpu_news());
        assert!(!Rc::ptr_eq(&soft.kit, &n.g.kit) && Rc::ptr_eq(&n.g.kit, &gpu.kit));
    }

    #[test]
    fn notches_share_the_device_and_lose_it_together() {
        let helper = Hidden::new();
        let gpu = GpuShared::new(helper.0).unwrap();
        let (mut a, mut b) = (TestNotch::new(&gpu), TestNotch::new(&gpu));
        let start = |a: &mut TestNotch, b: &mut TestNotch| {
            for n in [&mut *a, &mut *b] {
                n.g.wake();
                n.g.ensure_gpu();
            }
            helper.wait_for_the_device();
            a.g.ensure_gpu();
            b.g.ensure_gpu();
            assert!(Rc::ptr_eq(a.device(), b.device()), "uno para los dos");
        };
        start(&mut a, &mut b);
        assert!(!helper.told(), "se creó una vez");

        // Uno suelta lo suyo y vuelve, en la misma ventana y con el mismo
        // dispositivo, que el otro sigue usando.
        let first = Rc::downgrade(b.device());
        a.g.release_gpu_for_idle();
        assert!(!a.g.gpu_active() && b.g.gpu_active() && !a.g.gpu_news());
        a.g.wake();
        a.g.ensure_gpu();
        assert!(Rc::ptr_eq(a.device(), b.device()));

        // A uno le falla: el otro lo sabe por el aviso y no usa más el suyo.
        a.g.gpu_lost("test", windows::Win32::Foundation::E_FAIL.into());
        assert!(helper.told() && !helper.told());
        assert!(!a.g.gpu_active() && b.g.gpu_active() && b.g.gpu_news());
        b.g.sync_gpu();
        assert!(!b.g.gpu_active() && b.g.take_renderer_changed());
        assert!(first.upgrade().is_none(), "nadie se queda con el perdido");
        assert!(gpu.allowed());
        start(&mut a, &mut b);

        // En reposo, los dos sueltan lo suyo y con eso se va.
        let second = Rc::downgrade(a.device());
        a.g.release_gpu_for_idle();
        b.g.release_gpu_for_idle();
        gpu.release();
        assert!(second.upgrade().is_none() && !gpu.touched());
        assert!(!a.g.gpu_news() && !b.g.gpu_news(), "nadie lo vuelve a pedir");

        // Si uno no soltara lo suyo, sabría que ya no vale.
        start(&mut a, &mut b);
        a.g.release_gpu_for_idle();
        gpu.release();
        assert!(!a.g.gpu_news() && b.g.gpu_news());
    }

    /// Un notch con la GPU en marcha, «a la vista» sin enseñar sus ventanas.
    fn in_sight(gpu: &Rc<GpuShared>, helper: &Hidden) -> TestNotch {
        let mut n = TestNotch::new(gpu);
        closed_frame(&mut n.g, 1);
        n.g.present(0, 0).unwrap();
        n.g.shown = true;
        n.g.wake();
        n.g.ensure_gpu();
        helper.wait_for_the_device();
        n
    }

    /// Un frame y lo que hace la app al presentarlo. Da si dibujó la GPU.
    fn show(n: &mut TestNotch, k: u32) -> bool {
        closed_frame(&mut n.g, k);
        // Con la visual ya colocada, presentar no la enseña.
        n.g.visual_at = Some((0, 0, 614, 159));
        n.g.present(0, 0).unwrap();
        let gpu = n.g.gpu_active();
        if gpu {
            n.g.push_hit_mask(0, 0, &mask(), None).unwrap();
        }
        gpu
    }

    /// Frames hasta que dibuja la GPU. Da cuántos fueron por software.
    fn hand_over(n: &mut TestNotch, k: u32) -> u32 {
        for i in 0..10 {
            if show(n, k) {
                return i;
            }
            assert!(n.g.handing_over(), "la GPU espera");
            assert!(!n.g.warming.as_ref().unwrap().revealed, "aún no se enseña");
        }
        panic!("la GPU no toma nunca el relevo");
    }

    fn mask() -> HitMask {
        HitMask {
            rect: Some(Rect::new(200.0, 0.0, 100.0, 100.0)),
            notch: None,
        }
    }

    #[test]
    fn the_notch_is_never_gone_while_the_renderer_changes() {
        // D522: lo que se va espera a que lo que llega esté a la vista.
        let helper = Hidden::new();
        let gpu = GpuShared::new(helper.0).unwrap();
        let mut n = in_sight(&gpu, &helper);
        assert!(hand_over(&mut n, 2) > 0, "borró el dibujo por software en el primer frame");
        assert!(!n.g.handing_over() && n.g.gpu.as_ref().unwrap().revealed);

        // En reposo se suelta la GPU: su último frame sigue hasta el primero
        // por software, y con él se va el dispositivo.
        let device = Rc::downgrade(n.device());
        n.g.release_gpu_for_idle();
        gpu.release();
        assert!(!n.g.gpu_active() && n.g.take_renderer_changed());
        assert!(n.g.leaving.is_some(), "la ventana visual se quitó antes de tiempo");
        // Con prisa por volver, primero se pinta uno por software.
        n.g.wake();
        closed_frame(&mut n.g, 3);
        assert!(!n.g.gpu_active() && !gpu.touched());
        n.g.present(0, 0).unwrap();
        assert!(n.g.leaving.is_none());
        assert!(device.upgrade().is_none(), "nadie se queda con la GPU");
        assert!(n.g.pixels() == fresh_closed_frame(614, 159, 3));
    }

    #[test]
    fn a_frame_the_gpu_loses_is_not_pushed_from_the_mask() {
        // Al perderse a medio frame, en el DIB está la máscara: enseñarla era
        // quedarse sin notch.
        let helper = Hidden::new();
        let gpu = GpuShared::new(helper.0).unwrap();
        let mut n = in_sight(&gpu, &helper);
        hand_over(&mut n, 2);
        n.g.take_renderer_changed();
        closed_frame(&mut n.g, 3);
        n.g.gpu_lost("test", windows::Win32::Foundation::E_FAIL.into());
        // Perderse avisa igual que llegar: sin recogerlo, la espera de abajo no
        // esperaría al dispositivo nuevo.
        assert!(helper.told() && !helper.told());
        n.g.present(0, 0).unwrap();
        assert!(n.g.leaving.is_some() && n.g.soft_full, "sigue lo último de la GPU");
        assert!(n.g.take_renderer_changed(), "y pide el siguiente");
        closed_frame(&mut n.g, 4);
        n.g.present(0, 0).unwrap();
        assert!(n.g.leaving.is_none() && !n.g.soft_full);
        // Escondido, no se guarda nada.
        n.g.ensure_gpu();
        helper.wait_for_the_device();
        hand_over(&mut n, 5);
        n.g.set_shown(false);
        n.g.release_gpu_for_idle();
        assert!(n.g.leaving.is_none());
    }

    #[test]
    fn a_gpu_lost_before_its_turn_changes_nothing_in_sight() {
        // D529: mientras llega pinta el software, y con él se sigue.
        let helper = Hidden::new();
        let gpu = GpuShared::new(helper.0).unwrap();
        let mut n = in_sight(&gpu, &helper);
        assert!(!show(&mut n, 2) && n.g.handing_over());
        let device = Rc::downgrade(&n.g.warming.as_ref().unwrap().dev);
        n.g.gpu_lost("test", windows::Win32::Foundation::E_FAIL.into());
        assert!(!n.g.handing_over() && n.g.leaving.is_none());
        assert!(device.upgrade().is_none(), "nadie se queda con la perdida");
        assert!(helper.told() && !helper.told() && n.g.gpu_news(), "pide la siguiente");
        n.g.release_gpu_for_idle();
        assert!(!show(&mut n, 3) && !n.g.handing_over());
        // En reposo se suelta también la que no llegó a dibujar.
        n.g.wake();
        n.g.ensure_gpu();
        helper.wait_for_the_device();
        assert!(!show(&mut n, 4) && n.g.handing_over());
        n.g.release_gpu_for_idle();
        gpu.release();
        assert!(!n.g.handing_over() && !gpu.touched() && !n.g.gpu_news());
    }

    #[test]
    fn placing_the_visual_window_leaves_the_software_frame_whole() {
        // Colocarla borra el DIB: el frame siguiente, aunque cambie poco, lo
        // rehace entero (D529).
        let helper = Hidden::new();
        let gpu = GpuShared::new(helper.0).unwrap();
        let mut n = TestNotch::new(&gpu);
        closed_frame(&mut n.g, 1);
        n.g.present(0, 0).unwrap();
        n.g.place_visual(0, 0);
        drop(n.g.begin(RECT::default()).unwrap());
        n.g.end().unwrap();
        assert_eq!((n.g.dirty.right, n.g.dirty.bottom), (614, 159));
    }

    #[test]
    fn losing_the_device_does_not_end_the_glass() {
        // Con el dispositivo perdido, hacer el sombreador falla: el cristal se
        // quedaba en ahumado hasta reiniciar la app.
        use windows::Win32::Graphics::Dxgi::{DXGI_ERROR_DEVICE_REMOVED, DXGI_ERROR_DEVICE_RESET};
        for e in [DXGI_ERROR_DEVICE_REMOVED, DXGI_ERROR_DEVICE_RESET] {
            let helper = Hidden::new();
            let gpu = GpuShared::new(helper.0).unwrap();
            let mut n = TestNotch::new(&gpu);
            n.g.wake();
            n.g.ensure_gpu();
            helper.wait_for_the_device();
            n.g.ensure_gpu();
            assert!(n.g.gpu_active());
            n.g.no_glass_pass(e.into());
            assert!(n.g.glass_available() && !n.g.gpu_active());
            assert!(helper.told() && n.g.gpu_news(), "pide el siguiente");
        }
        // Donde no puede correr, no se insiste.
        let mut g = Gfx::software(96.0, HWND::default()).unwrap();
        g.no_glass_pass(windows::Win32::Foundation::E_NOTIMPL.into());
        assert!(!g.glass_available());
    }

    /// Una pantalla de mentira de `w`x`h` píxeles para el cristal: rayas, un
    /// degradado o blanco.
    fn behind(kind: usize, w: usize, h: usize) -> crate::services::backdrop::Frame {
        let mut px = Vec::with_capacity(w * h * 4);
        for y in 0..h {
            for x in 0..w {
                let bgr = match kind {
                    0 if (x / 8 + y / 12) % 2 == 0 => [40, 200, 90],
                    0 => [180, 60, 30],
                    1 => [(x * 255 / w) as u8, (y * 255 / h) as u8, 255 - (x * 200 / w) as u8],
                    _ => [255; 3],
                };
                px.extend(bgr.into_iter().chain([255]));
            }
        }
        crate::services::backdrop::Frame {
            w: w as i32,
            h: h as i32,
            px,
            left: 0,
            top: 0,
            generation: 1,
        }
    }

    /// Los dos cuerpos con los que se mira el cristal, cerrado y abierto (DIP).
    const GLASS_BODIES: [Rect; 2] = [Rect::new(232.0, 0.0, 150.0, 30.0), Rect::new(107.0, 0.0, 400.0, 140.0)];

    /// Un notch con la GPU en marcha en una pantalla a `scale`, o `None` (y lo
    /// deja dicho en los volcados de `test`) si no hay GPU de verdad. La
    /// ventana que escucha y lo que comparten van con él: tienen que vivir más.
    fn glass_stage(test: &str, scale: f32) -> Option<(Hidden, Rc<GpuShared>, TestNotch)> {
        let helper = Hidden::new();
        let gpu = GpuShared::new(helper.0).unwrap();
        let mut n = TestNotch::new(&gpu);
        n.g.set_dpi(96.0 * scale);
        n.g.set_surface((614.0 * scale) as i32, (159.0 * scale) as i32).unwrap();
        n.g.wake();
        n.g.ensure_gpu();
        helper.wait_for_the_device();
        n.g.ensure_gpu();
        if n.device().soft_adapter {
            crate::paint_bench::dump_without_gpu(test);
            return None;
        }
        Some((helper, gpu, n))
    }

    /// Pinta el cristal `style` con `prefs` sobre el fondo `kind`, sin la marca
    /// y con ella, deja las dos imágenes como `what` y mira que solo cambien
    /// los píxeles de la marca. El primero de los cuatro repite el color de
    /// debajo, redondeado y opaco (`glass.hlsl`): con los ajustes de serie sale
    /// igual que sin marca, y eso exige el test de siempre (`first_too` falso);
    /// con otros ajustes puede cambiar, y sigue siendo de la marca.
    fn glass_shot(
        n: &mut TestNotch,
        (style, prefs): (notchi_core::settings::Style, &notchi_core::glass_prefs::GlassPrefs),
        kind: usize,
        body: Rect,
        what: &str,
        first_too: bool,
    ) {
        let (w, h, scale) = (n.g.surf_w, n.g.surf_h, n.g.scale());
        let area = RECT {
            left: 0,
            top: 0,
            right: w,
            bottom: h,
        };
        let mut glass = crate::glass::Glass::with_copy(behind(kind, w as usize, h as usize));
        let base = notchi_core::glass::tuning_for(style).unwrap();
        let open = body.h > 100.0;
        let mut f = glass
            .frame(body, 14.0, 10.0, scale, prefs, base, &settled(body, open, None), 0.0, 0.0, &mut n.g)
            .expect("cristal");
        assert!(notchi_core::glass::thickness(body.h).bevel > 0.0);
        let mut shot = |marked: bool| {
            f.params.probe = marked;
            assert!(n.g.prepare_glass(&f.params, area) && n.g.freeze_glass(area));
            n.g.frozen_glass.take().expect("congelado").img
        };
        let (plain, marked) = (shot(false), shot(true));
        crate::paint_bench::dump_px(plain.width as i32, plain.height as i32, &plain.pixels, what);
        crate::paint_bench::dump_px(marked.width as i32, marked.height as i32, &marked.pixels, &format!("{what}-marca"));
        let at = crate::glass::probe_x(body, scale) as usize;
        let mark = at + usize::from(!first_too)..at + 4;
        for (i, (a, b)) in plain.pixels.chunks(4).zip(marked.pixels.chunks(4)).enumerate() {
            assert!(a == b || mark.contains(&i), "{what}, píxel {i}");
        }
    }

    /// Los fondos, los cristales y los tamaños del notch se pintan con el
    /// sombreador de verdad. Con `NOTCHI_DUMP` queda cada imagen, para
    /// compararlas byte a byte entre dos versiones (D420).
    #[test]
    fn the_mark_of_the_glass_is_four_pixels_and_nothing_else() {
        use notchi_core::glass_prefs::GlassPrefs;
        use notchi_core::settings::Style;
        let stage = glass_stage("the_mark_of_the_glass_is_four_pixels_and_nothing_else", 1.0);
        let Some((_helper, _gpu, mut n)) = stage else { return };
        for style in [Style::Liquid, Style::Frost] {
            for kind in 0..3 {
                for body in GLASS_BODIES {
                    let what = format!("cristal-{style:?}-{kind}-{}", body.h > 100.0);
                    glass_shot(&mut n, (style, &GlassPrefs::defaults(style)), kind, body, &what, false);
                }
            }
        }
    }

    /// El cristal con lo que se puede cambiar en sus ajustes, y a otras
    /// escalas: solo con `NOTCHI_DUMP`, para comparar las imágenes.
    #[test]
    fn every_dump_of_the_glass_with_other_settings() {
        use notchi_core::glass_prefs::{BlurQuality, GlassMode, GlassPrefs};
        use notchi_core::settings::Style;
        if !crate::paint_bench::dumping() {
            return;
        }
        type Change = fn(&mut GlassPrefs);
        let usual: (&str, Change) = ("serie", |_| {});
        let light: (&str, Change) = ("claro", |p| p.mode = GlassMode::Light);
        let changes: [(&str, Change); 9] = [
            light,
            ("oscuro", |p| p.mode = GlassMode::Dark),
            ("desenfoque-minimo", |p| p.blur = 0.25),
            ("desenfoque-maximo", |p| p.blur = 3.0),
            ("calidad-rapida", |p| p.blur_quality = BlurQuality::Fast),
            ("calidad-mejor", |p| p.blur_quality = BlurQuality::Best),
            ("tinte-fuerte", |p| p.see_through = 0.4),
            ("todo-al-maximo", |p| {
                (p.see_through, p.lens, p.rim) = (1.0, 1.15, 2.0);
                (p.dispersion, p.saturation, p.shadow) = (0.08, 2.2, 2.0);
            }),
            ("sin-adornos", |p| {
                (p.lens, p.rim, p.dispersion) = (0.0, 0.0, 0.0);
                (p.saturation, p.shadow) = (0.5, 0.0);
            }),
        ];
        for (scale, changes) in [
            (1.0, &changes[..]),
            (1.25, &[usual, light]),
            (1.5, &[usual, light]),
            (1.75, &[usual]),
        ] {
            let stage = glass_stage("every_dump_of_the_glass_with_other_settings", scale);
            let Some((_helper, _gpu, mut n)) = stage else { return };
            for style in [Style::Liquid, Style::Frost] {
                for (name, change) in changes {
                    let mut prefs = GlassPrefs::defaults(style);
                    change(&mut prefs);
                    for (kind, body) in (0..3).flat_map(|k| GLASS_BODIES.map(|b| (k, b))) {
                        let open = body.h > 100.0;
                        let what = format!("cristal-{style:?}-{kind}-{open}-{name}-{}", scale * 100.0);
                        glass_shot(&mut n, (style, &prefs), kind, body, &what, true);
                    }
                }
            }
        }
    }

    /// Una pantalla de dos franjas: hasta la fila `edge`, `up`; desde ahí, `down`.
    fn banded(w: usize, h: usize, edge: usize, (up, down): (u8, u8)) -> crate::services::backdrop::Frame {
        let mut f = behind(2, w, h);
        for (y, row) in f.px.chunks_mut(w * 4).enumerate() {
            let grey = if y < edge { up } else { down };
            row.chunks_mut(4).for_each(|p| p[..3].fill(grey));
        }
        f
    }

    fn settled(body: Rect, open: bool, foot: Option<Rect>) -> crate::glass::Settled {
        crate::glass::Settled { body, open, foot }
    }

    /// Los puntos de página se ven sobre una franja que solo coge el pie del
    /// notch (D613): es menos del 15 % del cuerpo y el tinte de D116 no la
    /// cuenta. Al abrir, el rebote pasaba de ahí y los puntos se veían hasta
    /// que el notch se asentaba. Con el sombreador de verdad.
    #[test]
    fn the_page_dots_are_seen_over_a_strip_of_their_colour() {
        use crate::pages::{header, PageKind};
        use notchi_core::glass::{contrast, tuning_for};
        use notchi_core::glass_prefs::{GlassMode, GlassPrefs};
        use notchi_core::settings::Style;
        let test = "the_page_dots_are_seen_over_a_strip_of_their_colour";
        let Some((_helper, _gpu, mut n)) = glass_stage(test, 1.0) else {
            return;
        };
        let (w, h) = (614, 159);
        let body = Rect::new(97.0, 0.0, crate::pages::PAGE_W, crate::pages::PAGE_H);
        let area = RECT {
            left: 0,
            top: 0,
            right: w,
            bottom: h,
        };
        let mut st = crate::state::AppState::new(Default::default(), Default::default());
        let mut view = crate::state::View::new(&st);
        view.page = PageKind::Water;
        let pages = crate::pages::enabled_pages(&st.settings, None).len();
        let foot = header::foot(body, pages);
        // La franja llega, no llega al percentil, o no hay ninguna.
        for (style, light, edge) in [Style::Liquid, Style::Frost]
            .into_iter()
            .flat_map(|s| [false, true].map(|l| (s, l)))
            .flat_map(|(s, l)| [100, 120, 159].map(|e| (s, l, e)))
        {
            let prefs = GlassPrefs {
                mode: if light { GlassMode::Light } else { GlassMode::Dark },
                see_through: 1.0,
                blur: 0.25,
                lens: 0.0,
                rim: 0.7,
                ..GlassPrefs::defaults(style)
            };
            let what = format!("puntos-{style:?}-{}-{edge}", if light { "claro" } else { "oscuro" });
            let mut glass = crate::glass::Glass::with_copy(banded(w as usize, h as usize, edge, if light { (255, 0) } else { (60, 255) }));
            let base = tuning_for(style).unwrap();
            let f = glass
                .frame(
                    body,
                    32.0,
                    22.0,
                    1.0,
                    &prefs,
                    base,
                    &settled(body, true, Some(foot)),
                    0.0,
                    0.0,
                    &mut n.g,
                )
                .expect("cristal");
            println!(
                "{what}: tinte {:.2}, claro {:.2}, placa {:.2}",
                f.params.tint, f.params.tint_light, f.plate
            );
            assert!(n.g.prepare_glass(&f.params, area) && n.g.freeze_glass(area));
            let img = n.g.frozen_glass.take().expect("congelado").img;
            for hover in [true, false] {
                view.plate = f.plate;
                st.ui.header = Default::default();
                let mut g = Gfx::software(96.0, HWND::default()).expect("Direct2D por software");
                g.set_surface(w, h).expect("DIB");
                g.set_look(if light { look::GLASS_LIGHT } else { look::SMOKE });
                g.pretend_frozen(img.clone(), area, (body, 32.0, 22.0));
                let mut input = crate::ui::Input {
                    mouse: hover.then_some(foot.center()).into(),
                    ..Default::default()
                };
                for i in 0..90 {
                    let mut c = g.begin(area).expect("begin");
                    assert!(c.frozen_glass(area, None));
                    let mut hits = Vec::new();
                    let mut ui = crate::ui::Ui::new(&mut c, &mut input, &mut hits, f64::from(i) / 60.0);
                    crate::pages::draw_open(&mut ui, &mut st, &mut view, body, PageKind::Water);
                    drop(c);
                    g.end().expect("end");
                }
                crate::paint_bench::dump(&g, &if hover { format!("{what}-iconos") } else { what.clone() });
                let px = g.pixels().2;
                let row = (foot.x as usize..foot.right() as usize).map(|x| {
                    let at = (133 * w as usize + x) * 4;
                    [2, 1, 0].map(|i| f32::from(px[at + i]) / 255.0)
                });
                let row: Vec<_> = row.collect();
                // El punto de la página de ahora, contra lo que tiene al lado.
                let ink = if light { look::LIGHT.ink } else { Color::white(1.0) };
                let ink = [ink.r, ink.g, ink.b];
                let most = row.iter().map(|c| contrast(*c, ink)).fold(1.0, f32::max);
                assert!(row.iter().any(|c| contrast(*c, ink) < 1.1), "{what}: sin punto");
                assert!(most >= 2.9, "{what}: {most:.2}");
                assert!(edge != 159 || f.plate == 0.0, "{what}: donde ya se veían, nada nuevo");
            }
        }
    }

    /// Un notch que se abre y se cierra sobre `screen`, fotograma a fotograma
    /// con el sombreador de verdad; con `other`, llega esa copia de la pantalla
    /// tantos fotogramas después de empezar a abrir. Da, de cada movimiento, la
    /// curva del brillo del cristal en cada fila de `rows` mientras está bien
    /// dentro del cuerpo.
    fn glass_run(
        n: &mut TestNotch,
        prefs: &notchi_core::glass_prefs::GlassPrefs,
        screen: crate::services::backdrop::Frame,
        mut other: Option<(usize, crate::services::backdrop::Frame)>,
        rows: &[usize],
        film: Option<&str>,
    ) -> Vec<Vec<f32>> {
        use crate::island::{shoulder_for, Geom, Island};
        let base = notchi_core::glass::tuning_for(notchi_core::settings::Style::Liquid).unwrap();
        let area = RECT {
            left: 0,
            top: 0,
            right: 614,
            bottom: 159,
        };
        let (shut, lifted, page) = (
            Geom::new(150.0, 30.0, 14.0),
            Geom::new(162.0, 34.0, 16.0),
            Geom::new(420.0, 140.0, 32.0),
        );
        let mut glass = crate::glass::Glass::with_copy(screen);
        let mut island = Island::new(shut);
        let (mut now, mut curves, mut shots) = (1.0, Vec::new(), 0);
        // Señalarlo lo levanta, a los 120 ms se abre, y luego se cierra.
        for (geom, frames) in [(shut, 2), (lifted, 7), (page, 60), (shut, 60)] {
            island.set_target(geom, now, true);
            let mut lines = vec![Vec::new(); rows.len()];
            for i in 0..frames {
                if geom == page && other.as_ref().is_some_and(|o| o.0 == i) {
                    glass.new_copy(other.take().unwrap().1);
                }
                now += 1.0 / 60.0;
                island.step(1.0 / 60.0, now);
                let to = settled(island.target_rect_at(307.0), geom == page, None);
                let (body, r) = (island.body_rect_at(307.0), island.current().r);
                let f = glass
                    .frame(body, r, shoulder_for(r), 1.0, prefs, base, &to, now, 1.0 / 60.0, &mut n.g)
                    .expect("cristal");
                assert!(n.g.prepare_glass(&f.params, area) && n.g.freeze_glass(area));
                let img = n.g.frozen_glass.take().expect("congelado").img;
                if let Some(name) = film.filter(|_| geom == page) {
                    shots += 1;
                    crate::paint_bench::dump_px(614, 159, &img.pixels, &format!("{name}-{shots:02}"));
                }
                for (row, line) in rows.iter().zip(&mut lines) {
                    // Lejos del borde: su luz se mueve con él.
                    if body.h > *row as f32 + 30.0 {
                        line.push(f32::from(img.pixels[(row * 614 + 307) * 4]) / 255.0);
                    }
                }
                assert!(i + 1 < frames || frames < 60 || !f.fading, "asentado, no pide frames");
            }
            curves.extend(lines);
        }
        curves
    }

    /// Los saltos de una curva: los fotogramas en que el brillo cambia más de
    /// lo que se nota de uno a otro; y si va y vuelve.
    fn jumps(curve: &[f32]) -> (usize, bool) {
        let steps: Vec<f32> = curve.windows(2).map(|w| w[1] - w[0]).collect();
        let there_and_back = steps.iter().any(|s| *s > 0.012) && steps.iter().any(|s| *s < -0.012);
        (steps.iter().filter(|s| s.abs() > 0.08).count(), there_and_back)
    }

    /// La transparencia al máximo, con la fluidez y la calidad de serie o las dos
    /// al máximo.
    fn see_through(mode: notchi_core::glass_prefs::GlassMode, most: bool) -> notchi_core::glass_prefs::GlassPrefs {
        use notchi_core::glass_prefs::{BlurQuality, Fluency};
        let (fluency, blur_quality) = if most {
            (Fluency::Max, BlurQuality::Best)
        } else {
            (Fluency::Normal, BlurQuality::Balanced)
        };
        notchi_core::glass_prefs::GlassPrefs {
            mode,
            see_through: 1.0,
            blur: 0.25,
            lens: 0.0,
            fluency,
            blur_quality,
            ..notchi_core::glass_prefs::GlassPrefs::defaults(notchi_core::settings::Style::Liquid)
        }
    }

    /// Al señalar, abrir y cerrar sobre bandas (lo que hay detrás de verdad: las
    /// barras de una ventana y su página), el cristal va a su brillo final sin
    /// saltos y sin ir y volver (D614). Se medía en el contorno que crece y
    /// rebota, y cada banda que cruzaba el percentil era un escalón a la vista.
    #[test]
    fn opening_the_glass_never_steps() {
        use notchi_core::glass_prefs::GlassMode;
        let Some((_helper, _gpu, mut n)) = glass_stage("opening_the_glass_never_steps", 1.0) else {
            return;
        };
        // Desde qué fila va cada gris.
        let screens: [&[(usize, u8)]; 8] = [
            &[(0, 20), (40, 60), (80, 82), (120, 255)],
            &[(0, 60), (24, 255), (60, 40), (120, 255)],
            &[(0, 40), (90, 255), (112, 40)],
            &[(0, 255), (36, 40)],
            &[(0, 40)],
            // Los mismos, al revés.
            &[(0, 235), (40, 195), (80, 173), (120, 0)],
            &[(0, 195), (24, 0), (60, 215), (120, 0)],
            &[(0, 215), (90, 0), (112, 215)],
        ];
        let mut worst = Vec::new();
        let levels = [GlassMode::Dark, GlassMode::Light, GlassMode::Auto].map(|m| [(m, false), (m, true)]);
        for (mode, most) in levels.into_iter().flatten() {
            for (i, bands) in screens.into_iter().enumerate() {
                let mut screen = behind(2, 614, 159);
                for (y, row) in screen.px.chunks_mut(614 * 4).enumerate() {
                    let grey = bands.iter().rev().find(|b| b.0 <= y).unwrap().1;
                    row.chunks_mut(4).for_each(|p| p[..3].fill(grey));
                }
                let film = (mode == GlassMode::Dark && !most && i == 0 && crate::paint_bench::dumping()).then_some("abrir");
                let curves = glass_run(&mut n, &see_through(mode, most), screen, None, &[10, 50, 100], film);
                for (k, c) in curves.iter().enumerate() {
                    let (steps, back) = jumps(c);
                    if steps > 0 || back {
                        worst.push(format!(
                            "{mode:?}, al máximo {most}, fondo {i}, curva {k}: {steps} saltos, ida y vuelta {back}"
                        ));
                    }
                }
            }
        }
        assert!(worst.is_empty(), "{worst:#?}");
    }

    /// La copia de la pantalla llega cada 16 a 100 ms según la fluidez (D134):
    /// una que cambia el tinte a medio abrir tampoco da un salto, llegue en el
    /// fotograma que llegue.
    #[test]
    fn a_copy_that_arrives_while_opening_does_not_step() {
        use notchi_core::glass_prefs::GlassMode;
        let Some((_helper, _gpu, mut n)) = glass_stage("a_copy_that_arrives_while_opening_does_not_step", 1.0) else {
            return;
        };
        for late in 0..=7 {
            // Lo que cambia queda por debajo de lo que se mira.
            let mut f = banded(614, 159, 115, (60, 255));
            f.generation = 2;
            let first = banded(614, 159, 159, (60, 255));
            for (k, c) in glass_run(
                &mut n,
                &see_through(GlassMode::Dark, late % 2 == 1),
                first,
                Some((late, f)),
                &[10, 50, 80],
                None,
            )
            .iter()
            .enumerate()
            {
                assert_eq!(jumps(c), (0, false), "la copia, {late} fotogramas después, curva {k}: {c:?}");
            }
        }
    }

    /// Lo que dice Windows de una ventana: sale en las capturas.
    fn seen(w: HWND) -> bool {
        let mut got = 0u32;
        unsafe { windows::Win32::UI::WindowsAndMessaging::GetWindowDisplayAffinity(w, &mut got) }.unwrap();
        got == 0
    }

    /// Una ventana que Windows no deja fuera de las capturas: es hija de otra.
    fn stubborn(parent: &Hidden) -> Hidden {
        use windows::Win32::UI::WindowsAndMessaging::*;
        let child = unsafe {
            CreateWindowExW(
                WINDOW_EX_STYLE(0),
                w!("STATIC"),
                w!(""),
                WS_CHILD,
                0,
                0,
                1,
                1,
                parent.0,
                None,
                None,
                None,
            )
        };
        let child = Hidden(child.expect("ventana"));
        assert!(!crate::window::set_affinity(child.0, true), "Windows se niega");
        child
    }

    #[test]
    fn with_the_setting_on_a_refused_visual_window_is_not_used() {
        // Gana la privacidad: el notch se pinta por software en su ventana,
        // que sí está fuera, y no sale en la grabación.
        use windows::Win32::UI::WindowsAndMessaging::IsWindow;
        let helper = Hidden::new();
        let gpu = GpuShared::new(helper.0).unwrap();
        let mut n = TestNotch::new(&gpu);
        n.g.wake();
        n.g.ensure_gpu();
        helper.wait_for_the_device();

        // Al nacer.
        n.g.visual = None;
        assert!(n.g.leave_out(By::User, true) && n.g.leave_out(By::Glass, true));
        n.g.adopt_visual(n.visual.0, false);
        assert!(!unsafe { IsWindow(n.visual.0) }.as_bool(), "sin ventana visual");
        assert!(n.g.capture.is_out() && !seen(n.island.0));
        assert!(n.g.without_visual() && !n.g.wants_gpu() && !n.g.gpu_news() && !n.g.glass_available());
        n.g.ensure_gpu();
        assert!(!n.g.gpu_active() && n.g.visual.is_none(), "no vuelve a intentarlo en cada frame");
        closed_frame(&mut n.g, 1);

        // Al quitar la opción, la GPU vuelve.
        assert!(n.g.leave_out(By::User, false) && seen(n.island.0));
        assert!(n.g.wants_gpu() && n.g.glass_available());

        // Al ponerla con la GPU en marcha.
        let parent = Hidden::new();
        let visual = stubborn(&parent);
        n.visual = Hidden::new();
        n.g.visual = Some(n.visual.0);
        n.g.ensure_gpu();
        assert!(n.g.gpu_active());
        n.g.visual = Some(visual.0);
        assert!(n.g.leave_out(By::User, true), "el notch está fuera");
        assert!(!n.g.gpu_active() && n.g.visual.is_none() && !seen(n.island.0));
        assert!(!unsafe { IsWindow(visual.0) }.as_bool());
    }

    #[test]
    fn for_the_glass_alone_a_refused_visual_window_puts_the_notch_back() {
        let helper = Hidden::new();
        let gpu = GpuShared::new(helper.0).unwrap();
        // Al nacer.
        let mut n = TestNotch::new(&gpu);
        n.g.visual = None;
        assert!(n.g.leave_out(By::Glass, true));
        n.g.adopt_visual(n.visual.0, false);
        assert!(!n.g.capture.is_out() && seen(n.island.0) && seen(n.visual.0));
        assert!(!n.g.without_visual() && n.g.visual.is_some(), "sigue con la GPU");
        // Al pedirlo con ella ya hecha, el cristal se entera y no arranca.
        let mut n = TestNotch::new(&gpu);
        let parent = Hidden::new();
        let visual = stubborn(&parent);
        n.g.visual = Some(visual.0);
        assert!(!n.g.leave_out(By::Glass, true));
        assert!(!n.g.capture.is_out() && seen(n.island.0) && !n.g.without_visual());
    }

    #[test]
    fn a_notch_that_windows_does_not_leave_out_stays_in() {
        // Ni la suya: la negativa de verdad.
        let helper = Hidden::new();
        let gpu = GpuShared::new(helper.0).unwrap();
        let parent = Hidden::new();
        let island = stubborn(&parent);
        let visual = Hidden::new();
        let mut g = Gfx::new(96.0, island.0, &gpu).unwrap();
        g.visual = Some(visual.0);
        assert!(!g.leave_out(By::User, true));
        assert!(!g.capture.is_out() && seen(visual.0) && !g.without_visual());
    }

    #[test]
    fn the_glass_only_hides_the_notch_if_the_user_does() {
        // D420: con la captura propia el notch sale en las demás, y arranca
        // con sus dos ventanas ya enseñadas: Windows no deja fuera las otras.
        use notchi_core::capture::CopyFrom::{Hidden as Out, OwnList};
        let helper = Hidden::new();
        let gpu = GpuShared::new(helper.0).unwrap();
        let mut n = TestNotch::new(&gpu);
        n.g.wake();
        n.g.ensure_gpu();
        helper.wait_for_the_device();
        n.g.ensure_gpu();
        assert!(n.g.gpu_active());
        let (tx, _rx) = std::sync::mpsc::channel();
        let sink = crate::events::EventSink::new(tx, crate::events::SendHwnd::new(helper.0));
        // Sin monitor de verdad: no se copia ninguna pantalla.
        let (monitor, rect) = (0, RECT::default());
        let mut glass = crate::glass::Glass::new(false);
        let both = |n: &TestNotch| (seen(n.island.0), seen(n.visual.0));

        n.g.visual_at = None;
        glass.sync(Some(OwnList), &sink, monitor, rect, &mut n.g);
        glass.follow(&sink, &n.g);
        assert!(!glass.copying(), "la visual aún no está puesta");
        n.g.visual_at = Some((0, 0, 614, 159));
        n.g.shown = false;
        glass.follow(&sink, &n.g);
        assert!(!glass.copying(), "ni a la vista");
        n.g.shown = true;
        glass.follow(&sink, &n.g);
        assert!(glass.copying() && both(&n) == (true, true));

        // El usuario lo oculta: la copia de siempre, con las dos fuera.
        n.g.leave_out(By::User, true);
        glass.sync(Some(Out), &sink, monitor, rect, &mut n.g);
        assert!(glass.copying() && both(&n) == (false, false));
        // Y al dejar de ocultarlo no sale hasta parar esa copia, que lo vería.
        n.g.leave_out(By::User, false);
        assert_eq!(both(&n), (false, false));
        glass.sync(Some(OwnList), &sink, monitor, rect, &mut n.g);
        assert!(!glass.copying() && both(&n) == (true, true));
        glass.follow(&sink, &n.g);
        assert!(glass.copying());
        glass.sync(None, &sink, monitor, rect, &mut n.g);
        assert!(!glass.copying() && both(&n) == (true, true));
        glass.follow(&sink, &n.g);
        assert!(!glass.copying(), "sin cristal, nada en marcha");
    }

    #[test]
    fn each_notch_leaves_the_captures_with_its_two_windows() {
        use windows::Win32::UI::WindowsAndMessaging::GetWindowDisplayAffinity;
        let helper = Hidden::new();
        let gpu = GpuShared::new(helper.0).unwrap();
        let (mut a, b) = (TestNotch::new(&gpu), TestNotch::new(&gpu));
        let out = |n: &TestNotch| {
            [&n.island, &n.visual].map(|w| {
                let mut got = 0u32;
                unsafe { GetWindowDisplayAffinity(w.0, &mut got) }.unwrap();
                got != 0
            })
        };
        assert_eq!(a.g.windows(), [a.island.0, a.visual.0]);
        assert!(a.g.leave_out(By::User, true));
        assert_eq!((out(&a), out(&b)), ([true; 2], [false; 2]), "cada notch, lo suyo");
        assert!(a.g.leave_out(By::Glass, true) && a.g.leave_out(By::User, false));
        assert_eq!(out(&a), [true; 2], "el cristal lo sigue pidiendo");
        assert!(a.g.leave_out(By::Glass, false));
        assert_eq!(out(&a), [false; 2]);
    }

    #[test]
    fn layers_that_share_a_surface_keep_what_each_one_drew_on_d3d() {
        // Con Direct3D lo pintado va por lotes, y las dos capas comparten
        // superficie: la primera no puede salir con lo de la segunda (D241).
        let still = Matrix3x2::identity();
        let square = |x: f32| Rect::new(x, 10.0, 40.0, 30.0);
        let mut stage = OnD3d::new(200, 60, 96.0);
        let px = stage.frame(|g| {
            let mut c = g.begin(RECT::default()).unwrap();
            c.clip(Rect::new(0.0, 0.0, 200.0, 60.0));
            let segs = notch_segments(Rect::new(5.0, 0.0, 190.0, 58.0), 10.0, 5.0);
            for x in [10.0, 100.0] {
                c.layered_in(Some(&segs), Rect::new(0.0, 0.0, 200.0, 60.0), 0.5, still, |c| {
                    c.fill_rect(square(x), Color::white(1.0));
                });
            }
            c.unclip();
            drop(c);
            g.end().unwrap();
        });
        assert_eq!(stage.g.layers.len(), 1);
        let at = |x: usize| px[(25 * 200 + x) * 4 + 3];
        assert_eq!([at(5), at(30), at(75), at(120), at(180)], [0, 128, 0, 128, 0]);
    }

    #[test]
    fn layers_one_after_another_share_a_surface() {
        // Lo que se va y lo que entra al abrir se componen uno tras otro: una
        // superficie basta, y la segunda costaba 2 MB de GPU que el
        // controlador no devuelve hasta soltar el dispositivo (D241).
        let still = Matrix3x2::identity();
        let full = RECT {
            left: 0,
            top: 0,
            right: 200,
            bottom: 60,
        };
        let square = |x: f32| Rect::new(x, 10.0, 40.0, 30.0);
        let frame = |parts: &[(f32, f32)], nested: bool| {
            let mut g = Gfx::software(96.0, HWND::default()).unwrap();
            g.set_surface(200, 60).unwrap();
            let mut c = g.begin(full).unwrap();
            for &(x, alpha) in parts {
                c.layered(square(x), alpha, still, |c| {
                    c.fill_rrect(square(x), 8.0, Color::white(1.0));
                    if nested {
                        c.layered(square(x), 0.5, still, |c| c.fill_rect(square(x), Color::black(1.0)));
                    }
                });
            }
            drop(c);
            g.end().unwrap();
            (g.layers.len(), g.pixels().2)
        };
        let (n, both) = frame(&[(10.0, 0.5), (100.0, 0.8)], false);
        assert_eq!(n, 1);
        // La primera no se lleva lo que se pintó después en su superficie.
        let (first, second) = (frame(&[(10.0, 0.5)], false).1, frame(&[(100.0, 0.8)], false).1);
        assert!(first.iter().any(|b| *b != 0) && second.iter().any(|b| *b != 0));
        let sum: Vec<u8> = first.iter().zip(&second).map(|(a, b)| a + b).collect();
        assert!(both == sum);
        // Una dentro de otra sí necesita la suya.
        assert_eq!(frame(&[(10.0, 1.0), (100.0, 1.0)], true).0, 2);
    }

    #[test]
    fn a_failure_seen_while_composing_a_layer_ends_the_frame_with_it() {
        // `Flush` devuelve el fallo y lo olvida: sin guardarlo, `end` daba por
        // bueno un frame a medias, y con la GPU perdida nadie se enteraba (D241).
        let mut g = Gfx::software(96.0, HWND::default()).unwrap();
        g.set_surface(614, 159).unwrap();
        closed_frame(&mut g, 1);
        let area = Rect::new(10.0, 0.0, 100.0, 30.0);
        let still = Matrix3x2::identity();
        // Suelto, y dentro de otra capa, que tiene su propio estado de error.
        for nested in [false, true] {
            let binds = g.soft.binds;
            let mut c = g.begin(RECT::default()).unwrap();
            let bad = |c: &mut Canvas| {
                // Quitar un recorte de más: una capa ya trae el suyo.
                for _ in 0..2 {
                    unsafe { c.g.rt.PopAxisAlignedClip() };
                }
                c.layered(area, 1.0, still, |c| c.fill_rect(area, Color::white(1.0)));
            };
            if nested {
                c.layered(area, 1.0, still, bad);
            } else {
                bad(&mut c);
            }
            drop(c);
            assert!(g.end().is_err(), "dentro de otra: {nested}");
            // El siguiente enlaza de nuevo, sale entero y ya no arrastra el fallo.
            g.soft_full = true;
            closed_frame(&mut g, 2);
            assert_eq!(g.soft.binds, binds + 1);
            assert!(g.pixels() == fresh_closed_frame(614, 159, 2));
        }
    }

    #[test]
    fn a_layer_is_cut_to_the_outline() {
        // Una capa blanca recortada a la silueta es la silueta rellena de
        // blanco: mismos bordes suavizados, y nada fuera (D241).
        let segs = notch_segments(Rect::new(40.0, 0.0, 120.0, 40.0), 14.0, 6.0);
        let full = RECT {
            left: 0,
            top: 0,
            right: 200,
            bottom: 60,
        };
        let paint = |draw: &dyn Fn(&mut Canvas)| {
            let mut g = Gfx::software(96.0, HWND::default()).unwrap();
            g.set_surface(200, 60).unwrap();
            let mut c = g.begin(full).unwrap();
            draw(&mut c);
            drop(c);
            g.end().unwrap();
            g.pixels().2
        };
        let all = Rect::new(0.0, 0.0, 200.0, 60.0);
        let still = Matrix3x2::identity();
        let cut = paint(&|c| c.layered_in(Some(&segs), all, 1.0, still, |c| c.fill_rect(all, Color::white(1.0))));
        let want = paint(&|c| c.path(&segs, Some(Color::white(1.0)), None));
        assert!(want.contains(&255) && want.contains(&0));
        assert!(cut.iter().zip(&want).all(|(a, b)| a.abs_diff(*b) <= 1));
        // Lo que la silueta tiene fuera de la capa se queda sin pintar,
        // aunque la capa se mueva y la superficie traiga lo de antes.
        let half = Rect::new(0.0, 0.0, 100.0, 60.0);
        let moved = Matrix3x2::translation(-20.0, 0.0);
        let part = paint(&|c| {
            c.layered(all, 0.0, still, |c| c.fill_rect(all, Color::white(1.0)));
            c.layered_in(Some(&segs), half, 1.0, moved, |c| c.fill_rect(all, Color::white(1.0)));
        });
        let at = |v: &[u8], x: usize, y: usize| v[(y * 200 + x) * 4];
        assert_eq!((at(&part, 60, 20), at(&part, 100, 20)), (255, 0));
    }

    #[test]
    fn a_layer_that_cannot_be_made_is_still_cut_to_the_outline() {
        // Sin superficie o sin pincel se vuelve a la máscara de antes: ni se
        // sale de la silueta ni desaparece el contenido (D241).
        let segs = notch_segments(Rect::new(40.0, 0.0, 120.0, 40.0), 14.0, 6.0);
        let all = Rect::new(0.0, 0.0, 200.0, 60.0);
        let full = RECT {
            left: 0,
            top: 0,
            right: 200,
            bottom: 60,
        };
        let moved = Matrix3x2::translation(-20.0, 0.0);
        let half = Rect::new(0.0, 0.0, 100.0, 60.0);
        let frame = |fail: Option<LayerPart>| {
            let mut g = Gfx::software(96.0, HWND::default()).unwrap();
            g.set_surface(200, 60).unwrap();
            g.fail = fail;
            let mut c = g.begin(full).unwrap();
            c.layered_in(Some(&segs), all, 0.8, moved, |c| c.fill_rect(half, Color::white(1.0)));
            // La máscara y la transformación se quitan: esto va entero.
            c.fill_rect(Rect::new(180.0, 50.0, 20.0, 10.0), Color::white(1.0));
            drop(c);
            g.end().unwrap();
            (g.pixels().2, g.layer_warned)
        };
        let (want, warned) = frame(None);
        assert!(!warned);
        let at = |v: &[u8], x: usize, y: usize| v[(y * 200 + x) * 4 + 3];
        assert_eq!(
            [at(&want, 60, 20), at(&want, 20, 20), at(&want, 100, 20), at(&want, 190, 55)],
            [204, 0, 0, 255]
        );
        for fail in [LayerPart::Surface, LayerPart::Brush] {
            let (got, warned) = frame(Some(fail));
            assert!(warned, "{fail:?}: una línea en el log");
            let worst = got.iter().zip(&want).map(|(a, b)| a.abs_diff(*b)).max().unwrap();
            assert!(worst <= 2, "{fail:?}: {worst}");
        }
    }

    #[test]
    fn dib_capacity_rounds_to_64() {
        assert_eq!(dib_capacity(600, 170), (640, 192));
        assert_eq!(dib_capacity(1000, 520), (1024, 576));
        assert_eq!(dib_capacity(512, 128), (512, 128));
    }

    #[test]
    fn mask_bounds_cover_each_shape() {
        let body = Rect::new(100.0, 0.0, 84.0, 30.0);
        let notch = HitMask {
            rect: None,
            notch: Some((body, 14.0, 9.0)),
        };
        assert_eq!(
            notch.bounds(),
            Some(Rect::new(91.0, 0.0, 102.0, 30.0)),
            "the body and both shoulders"
        );
        let open = Rect::new(80.0, 0.0, 660.0, 245.0);
        assert_eq!(
            HitMask {
                rect: Some(open),
                notch: None
            }
            .bounds(),
            Some(open)
        );
        assert_eq!(HitMask { rect: None, notch: None }.bounds(), None);
    }

    #[test]
    fn hit_mask_contains_only_the_shape() {
        let m = HitMask {
            rect: Some(Rect::new(0.0, 0.0, 4.0, 2.0)),
            notch: None,
        };
        assert!(m.contains(pt(1.5, 0.5)));
        assert!(!m.contains(pt(4.5, 1.5)));
        assert!(!HitMask { rect: None, notch: None }.contains(pt(1.0, 1.0)));
    }

    #[test]
    fn notch_contains_body_and_shoulders() {
        let body = Rect::new(100.0, 0.0, 84.0, 30.0);
        let m = HitMask {
            rect: None,
            notch: Some((body, 14.0, 9.0)),
        };
        assert!(
            m.contains(pt(142.0, 0.0)) && m.contains(pt(142.0, 29.5)),
            "the body from the top edge down"
        );
        assert!(m.contains(pt(100.5, 0.5)), "the body's flat top corner");
        assert!(!m.contains(pt(100.5, 29.5)), "the bottom corners are round");
        assert!(
            m.contains(pt(99.0, 0.5)) && m.contains(pt(185.0, 0.5)),
            "a shoulder next to the body at the edge"
        );
        assert!(!m.contains(pt(99.0, 8.5)), "the shoulder thins out down the side");
        assert!(!m.contains(pt(91.5, 0.2)), "and out along the edge");
        assert!(!m.contains(pt(90.0, 0.0)) && !m.contains(pt(194.5, 0.0)), "past the shoulders");
        assert!(!m.contains(pt(142.0, 30.0)), "below");
        // A body shorter than the shoulder (the minimal strip): the shoulders shrink with it.
        let strip = Rect::new(100.0, 0.0, 150.0, 5.0);
        let h = HitMask {
            rect: None,
            notch: Some((strip, 2.5, 9.0)),
        };
        assert!(h.contains(pt(99.0, 0.5)) && !h.contains(pt(99.0, 5.5)));
    }

    #[test]
    fn px_rect_grows_outwards_and_clamps() {
        let r = px_rect(Rect::new(10.2, 0.0, 5.5, 3.0), 2.0, 1, 100, 10);
        assert_eq!((r.left, r.top, r.right, r.bottom), (19, 0, 33, 7));
        let big = px_rect(Rect::new(-5.0, -5.0, 500.0, 500.0), 1.0, 0, 100, 10);
        assert_eq!((big.left, big.top, big.right, big.bottom), (0, 0, 100, 10));
    }
}
