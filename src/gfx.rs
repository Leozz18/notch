//! Disegno: Direct2D su una superficie composta direttamente da Windows.

use crate::{dots, media::ART, settings::Settings};
use std::cell::Cell;
use windows::Win32::Foundation::{HMODULE, HWND};
use windows::Win32::Graphics::Direct2D::Common::*;
use windows::Win32::Graphics::Direct2D::*;
use windows::Win32::Graphics::Direct3D::*;
use windows::Win32::Graphics::Direct3D11::*;
use windows::Win32::Graphics::DirectComposition::*;
use windows::Win32::Graphics::DirectWrite::*;
use windows::Win32::Graphics::Dxgi::Common::*;
use windows::Win32::Graphics::Dxgi::*;
use windows::core::{Interface, Result, w};
use windows_numerics::{Matrix3x2, Vector2};

#[derive(Clone, Copy, PartialEq)]
pub struct Color(f32, f32, f32);

/// Colori del tema scelto.
#[derive(Clone, Copy, PartialEq)]
pub struct Palette {
    pub bg: Color,
    pub surface: Color,
    pub raised: Color,
    pub dim: Color,
    pub muted: Color,
    pub fg: Color,
    pub accent: Color,
}

thread_local! {
    static PALETTE: Cell<Palette> = Cell::new(Settings::default().palette());
}

pub fn set_palette(p: Palette) {
    PALETTE.set(p);
}

macro_rules! tones {
    ($($n:ident)*) => { $(pub fn $n() -> Color { PALETTE.get().$n })* };
}
tones!(bg surface raised dim muted fg accent);

/// Bianco appena spento, per i pulsanti chiari sotto il mouse.
pub fn pressed() -> Color {
    fg().mix(bg(), 0.14)
}
impl Color {
    pub fn mix(self, to: Color, t: f32) -> Color {
        let f = |a: f32, b: f32| a + (b - a) * t.clamp(0.0, 1.0);
        Color(f(self.0, to.0), f(self.1, to.1), f(self.2, to.2))
    }
    /// Bianco o nero, quello che si legge meglio sopra questo colore.
    pub fn ink(self) -> Color {
        let light = 0.299 * self.0 + 0.587 * self.1 + 0.114 * self.2;
        Color::hex(if light > 0.6 { 0x000000 } else { 0xFFFFFF })
    }
    /// Scritto come RRGGBB.
    pub fn print(self) -> String {
        let b = |x: f32| (x * 255.0).round() as u8;
        format!("{:02X}{:02X}{:02X}", b(self.0), b(self.1), b(self.2))
    }
    pub const fn hex(c: u32) -> Color {
        Color((c >> 16 & 255) as f32 / 255.0, (c >> 8 & 255) as f32 / 255.0, (c & 255) as f32 / 255.0)
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Rect {
    pub x: f32,
    pub y: f32,
    pub w: f32,
    pub h: f32,
}

pub const fn rect(x: f32, y: f32, w: f32, h: f32) -> Rect {
    Rect { x, y, w, h }
}

impl Rect {
    pub fn has(&self, x: f32, y: f32) -> bool {
        x >= self.x && x < self.x + self.w && y >= self.y && y < self.y + self.h
    }
    fn d2d(&self) -> D2D_RECT_F {
        D2D_RECT_F { left: self.x, top: self.y, right: self.x + self.w, bottom: self.y + self.h }
    }
}

#[derive(Clone, Copy)]
pub enum Align {
    Left,
    Center,
    Right,
}

pub struct Gfx {
    ctx: ID2D1DeviceContext,
    swap: IDXGISwapChain1,
    brush: ID2D1SolidColorBrush,
    write: IDWriteFactory,
    formats: Vec<((u32, bool), IDWriteTextFormat)>,
    art: Option<ID2D1BitmapBrush>,
    /// Icone delle app già passate alla scheda grafica.
    icons: Vec<(u64, ID2D1Bitmap)>,
    dashes: Option<ID2D1StrokeStyle>,
    pub scale: f32,
    /// Opacità e origine applicate a tutto ciò che si disegna.
    pub alpha: f32,
    ox: f32,
    oy: f32,
    _tree: (IDCompositionDevice, IDCompositionTarget, IDCompositionVisual),
}

impl Gfx {
    pub fn new(hwnd: HWND, width: u32, height: u32, scale: f32) -> Result<Self> {
        unsafe {
            let dxgi: IDXGIFactory6 = CreateDXGIFactory2(DXGI_CREATE_FACTORY_FLAGS(0))?;
            // La GPU a basso consumo: quella dedicata resta spenta o libera per i giochi.
            let d3d = dxgi
                .EnumAdapterByGpuPreference::<IDXGIAdapter1>(0, DXGI_GPU_PREFERENCE_MINIMUM_POWER)
                .and_then(|a| device(Some(&a)))
                .or_else(|_| device(None))?;
            let dxgi_dev: IDXGIDevice1 = d3d.cast()?;
            dxgi_dev.SetMaximumFrameLatency(1)?;

            let factory: ID2D1Factory1 = D2D1CreateFactory(D2D1_FACTORY_TYPE_SINGLE_THREADED, None)?;
            let ctx = factory.CreateDevice(&dxgi_dev)?.CreateDeviceContext(D2D1_DEVICE_CONTEXT_OPTIONS_NONE)?;
            let desc = DXGI_SWAP_CHAIN_DESC1 {
                Width: width,
                Height: height,
                Format: DXGI_FORMAT_B8G8R8A8_UNORM,
                SampleDesc: DXGI_SAMPLE_DESC { Count: 1, Quality: 0 },
                BufferUsage: DXGI_USAGE_RENDER_TARGET_OUTPUT,
                BufferCount: 2,
                Scaling: DXGI_SCALING_STRETCH,
                SwapEffect: DXGI_SWAP_EFFECT_FLIP_DISCARD,
                AlphaMode: DXGI_ALPHA_MODE_PREMULTIPLIED,
                ..Default::default()
            };
            let swap = dxgi.CreateSwapChainForComposition(&d3d, &desc, None)?;
            let back: IDXGISurface = swap.GetBuffer(0)?;
            let props = D2D1_BITMAP_PROPERTIES1 {
                pixelFormat: D2D1_PIXEL_FORMAT {
                    format: DXGI_FORMAT_B8G8R8A8_UNORM,
                    alphaMode: D2D1_ALPHA_MODE_PREMULTIPLIED,
                },
                dpiX: 96.0,
                dpiY: 96.0,
                bitmapOptions: D2D1_BITMAP_OPTIONS_TARGET | D2D1_BITMAP_OPTIONS_CANNOT_DRAW,
                ..Default::default()
            };
            let target = ctx.CreateBitmapFromDxgiSurface(&back, Some(&props))?;
            ctx.SetTarget(&target);
            ctx.SetTextAntialiasMode(D2D1_TEXT_ANTIALIAS_MODE_GRAYSCALE);

            let comp: IDCompositionDevice = DCompositionCreateDevice(&dxgi_dev)?;
            let comp_target = comp.CreateTargetForHwnd(hwnd, true)?;
            let visual = comp.CreateVisual()?;
            visual.SetContent(&swap)?;
            comp_target.SetRoot(&visual)?;
            comp.Commit()?;

            let dotted = D2D1_STROKE_STYLE_PROPERTIES {
                dashCap: D2D1_CAP_STYLE_ROUND,
                dashStyle: D2D1_DASH_STYLE_CUSTOM,
                ..Default::default()
            };
            let any: &ID2D1Factory = &factory;
            let dashes = any.CreateStrokeStyle(&dotted, Some(&[0.0, 3.4])).ok();

            Ok(Self {
                dashes,
                brush: ctx.CreateSolidColorBrush(&D2D1_COLOR_F::default(), None)?,
                write: DWriteCreateFactory(DWRITE_FACTORY_TYPE_SHARED)?,
                ctx,
                swap,
                formats: Vec::new(),
                art: None,
                icons: Vec::new(),
                scale,
                alpha: 1.0,
                ox: 0.0,
                oy: 0.0,
                _tree: (comp, comp_target, visual),
            })
        }
    }

    pub fn begin(&mut self) {
        unsafe {
            self.ctx.BeginDraw();
            self.ctx.Clear(None);
        }
        self.origin(0.0, 0.0);
        self.alpha = 1.0;
    }

    /// Mostra il fotogramma, aspettando lo schermo.
    pub fn end(&mut self) -> Result<()> {
        unsafe {
            self.ctx.EndDraw(None, None)?;
            self.swap.Present(1, DXGI_PRESENT(0)).ok()
        }
    }

    /// Sposta l'origine, allineandola ai pixel per tenere nitidi punti e testo.
    pub fn origin(&mut self, x: f32, y: f32) {
        self.ox = self.px(x);
        self.oy = self.px(y);
        let s = self.scale;
        let m = Matrix3x2 { M11: s, M12: 0.0, M21: 0.0, M22: s, M31: self.ox * s, M32: self.oy * s };
        unsafe { self.ctx.SetTransform(&m) };
    }

    pub fn px(&self, v: f32) -> f32 {
        (v * self.scale).round() / self.scale
    }

    /// Ritaglia sulla sagoma arrotondata del notch; `false` se non è stato possibile.
    pub fn clip(&self, r: Rect, radius: f32) -> bool {
        let rr = D2D1_ROUNDED_RECT { rect: r.d2d(), radiusX: radius, radiusY: radius };
        unsafe {
            let Ok(shape) = self.ctx.GetFactory().and_then(|f| f.CreateRoundedRectangleGeometry(&rr)) else {
                return false;
            };
            let mut layer = D2D1_LAYER_PARAMETERS1 {
                contentBounds: r.d2d(),
                geometricMask: std::mem::ManuallyDrop::new(shape.cast().ok()),
                maskAntialiasMode: D2D1_ANTIALIAS_MODE_PER_PRIMITIVE,
                maskTransform: Matrix3x2::identity(),
                opacity: 1.0,
                ..Default::default()
            };
            self.ctx.PushLayer(&layer, None);
            std::mem::ManuallyDrop::drop(&mut layer.geometricMask);
        }
        true
    }
    pub fn unclip(&self) {
        unsafe { self.ctx.PopLayer() };
    }

    fn paint(&self, c: Color) -> &ID2D1SolidColorBrush {
        unsafe { self.brush.SetColor(&D2D1_COLOR_F { r: c.0, g: c.1, b: c.2, a: self.alpha }) };
        &self.brush
    }

    pub fn fill(&self, r: Rect, radius: f32, c: Color) {
        let rr = D2D1_ROUNDED_RECT { rect: r.d2d(), radiusX: radius, radiusY: radius };
        unsafe { self.ctx.FillRoundedRectangle(&rr, self.paint(c)) };
    }

    pub fn dot(&self, cx: f32, cy: f32, size: f32, c: Color) {
        let e = D2D1_ELLIPSE { point: Vector2 { X: cx, Y: cy }, radiusX: size / 2.0, radiusY: size / 2.0 };
        unsafe { self.ctx.FillEllipse(&e, self.paint(c)) };
    }

    /// Contorno interno al riquadro, continuo o a puntini.
    pub fn stroke(&self, r: Rect, radius: f32, width: f32, dotted: bool, c: Color) {
        let k = width / 2.0;
        let r = rect(r.x + k, r.y + k, r.w - width, r.h - width);
        let rr = D2D1_ROUNDED_RECT { rect: r.d2d(), radiusX: radius - k, radiusY: radius - k };
        let style = self.dashes.as_ref().filter(|_| dotted);
        unsafe { self.ctx.DrawRoundedRectangle(&rr, self.paint(c), width, style) };
    }

    /// Disegno a punti centrato: `#` è un punto acceso.
    pub fn icon(&self, rows: &[&str], cx: f32, cy: f32, pitch: f32, c: Color) {
        let cols = rows.first().map_or(0, |r| r.len());
        let (x0, y0) = (cx - cols as f32 * pitch / 2.0, cy - rows.len() as f32 * pitch / 2.0);
        for (j, row) in rows.iter().enumerate() {
            for (i, _) in row.bytes().enumerate().filter(|b| b.1 == b'#') {
                self.dot(x0 + (i as f32 + 0.5) * pitch, y0 + (j as f32 + 0.5) * pitch, pitch * 0.86, c);
            }
        }
    }

    /// Fila di `n` punti, i primi `on` accesi.
    #[allow(clippy::too_many_arguments)]
    pub fn row(&self, x: f32, cy: f32, n: usize, on: usize, size: f32, pitch: f32, c: Color) {
        for i in 0..n {
            self.dot(x + size / 2.0 + i as f32 * pitch, cy, size, if i < on { c } else { dim() });
        }
    }

    pub fn pitch(&self, wanted: f32) -> f32 {
        (wanted * self.scale).round().max(1.0) / self.scale
    }

    pub fn digits_width(&self, s: &str, pitch: f32) -> f32 {
        dots::text_cells(s) as f32 * self.pitch(pitch)
    }

    /// Testo a matrice di punti, centrato in verticale su `cy`.
    pub fn digits(&self, s: &str, x: f32, cy: f32, pitch: f32, c: Color) {
        let p = self.pitch(pitch);
        let (x, y) = (self.px(x), self.px(cy - 3.5 * p));
        dots::text(s, |i, j| self.dot(x + (i as f32 + 0.5) * p, y + (j as f32 + 0.5) * p, p * 0.86, c));
    }

    fn format(&mut self, size: f32, strong: bool) -> Result<IDWriteTextFormat> {
        let key = (size.to_bits(), strong);
        if let Some((_, f)) = self.formats.iter().find(|(k, _)| *k == key) {
            return Ok(f.clone());
        }
        unsafe {
            let weight = if strong { DWRITE_FONT_WEIGHT_SEMI_BOLD } else { DWRITE_FONT_WEIGHT_NORMAL };
            let f = self.write.CreateTextFormat(
                w!("Segoe UI Variable Text"),
                None,
                weight,
                DWRITE_FONT_STYLE_NORMAL,
                DWRITE_FONT_STRETCH_NORMAL,
                size,
                w!("it-it"),
            )?;
            f.SetWordWrapping(DWRITE_WORD_WRAPPING_NO_WRAP)?;
            f.SetParagraphAlignment(DWRITE_PARAGRAPH_ALIGNMENT_CENTER)?;
            let dots = self.write.CreateEllipsisTrimmingSign(&f)?;
            let trim = DWRITE_TRIMMING { granularity: DWRITE_TRIMMING_GRANULARITY_CHARACTER, ..Default::default() };
            f.SetTrimming(&trim, &dots)?;
            self.formats.push((key, f.clone()));
            Ok(f)
        }
    }

    /// Testo centrato in verticale nel riquadro; se non ci sta finisce con i puntini.
    pub fn text(&mut self, s: &str, r: Rect, size: f32, strong: bool, align: Align, c: Color) {
        let Ok(f) = self.format(size, strong) else { return };
        let wide: Vec<u16> = s.encode_utf16().collect();
        unsafe {
            let _ = f.SetTextAlignment(match align {
                Align::Left => DWRITE_TEXT_ALIGNMENT_LEADING,
                Align::Center => DWRITE_TEXT_ALIGNMENT_CENTER,
                Align::Right => DWRITE_TEXT_ALIGNMENT_TRAILING,
            });
            self.ctx.DrawText(
                &wide,
                &f,
                &r.d2d(),
                self.paint(c),
                D2D1_DRAW_TEXT_OPTIONS_CLIP,
                DWRITE_MEASURING_MODE_NATURAL,
            );
        }
    }

    /// Larghezza di una riga di testo, spazi finali compresi.
    pub fn text_width(&mut self, s: &str, size: f32, strong: bool) -> f32 {
        let Ok(f) = self.format(size, strong) else { return 0.0 };
        let wide: Vec<u16> = s.encode_utf16().collect();
        let mut m = DWRITE_TEXT_METRICS::default();
        let ok = unsafe { self.write.CreateTextLayout(&wide, &f, 4000.0, 100.0).and_then(|l| l.GetMetrics(&mut m)) };
        ok.map_or(0.0, |_| m.widthIncludingTrailingWhitespace)
    }

    fn bitmap(&self, size: u32, px: &[u8]) -> Option<ID2D1Bitmap> {
        let props = D2D1_BITMAP_PROPERTIES {
            pixelFormat: D2D1_PIXEL_FORMAT {
                format: DXGI_FORMAT_B8G8R8A8_UNORM,
                alphaMode: D2D1_ALPHA_MODE_PREMULTIPLIED,
            },
            dpiX: 96.0,
            dpiY: 96.0,
        };
        let base: &ID2D1RenderTarget = &self.ctx;
        unsafe { base.CreateBitmap(D2D_SIZE_U { width: size, height: size }, Some(px.as_ptr().cast()), size * 4, &props).ok() }
    }

    pub fn set_art(&mut self, px: Option<&[u8]>) {
        self.art = px.and_then(|px| unsafe {
            let bmp = self.bitmap(ART, px)?;
            let base: &ID2D1RenderTarget = &self.ctx;
            base.CreateBitmapBrush(&bmp, None, None).ok()
        });
    }

    /// Icona quadrata; `id` la ritrova al disegno dopo.
    pub fn picture(&mut self, id: u64, size: u32, px: &[u8], r: Rect) {
        if !self.icons.iter().any(|i| i.0 == id) {
            let Some(b) = self.bitmap(size, px) else { return };
            self.icons.push((id, b));
        }
        let Some((_, b)) = self.icons.iter().find(|i| i.0 == id) else { return };
        let r = rect(self.px(r.x), self.px(r.y), self.px(r.w), self.px(r.h)).d2d();
        let base: &ID2D1RenderTarget = &self.ctx;
        unsafe { base.DrawBitmap(b, Some(&r), self.alpha, D2D1_BITMAP_INTERPOLATION_MODE_LINEAR, None) };
    }

    pub fn forget_pictures(&mut self) {
        self.icons.clear();
    }

    /// Copertina con angoli arrotondati; rossa se il brano non ne ha una.
    pub fn cover(&self, r: Rect, radius: f32) {
        let Some(b) = &self.art else { return self.fill(r, radius, accent()) };
        let k = r.w / ART as f32;
        let rr = D2D1_ROUNDED_RECT { rect: r.d2d(), radiusX: radius, radiusY: radius };
        unsafe {
            b.SetTransform(&Matrix3x2 { M11: k, M12: 0.0, M21: 0.0, M22: k, M31: r.x, M32: r.y });
            b.SetOpacity(self.alpha);
            self.ctx.FillRoundedRectangle(&rr, b);
        }
    }
}

fn device(adapter: Option<&IDXGIAdapter1>) -> Result<ID3D11Device> {
    let mut dev = None;
    let kind = if adapter.is_some() { D3D_DRIVER_TYPE_UNKNOWN } else { D3D_DRIVER_TYPE_WARP };
    unsafe {
        D3D11CreateDevice(
            adapter.map(|a| a.cast::<IDXGIAdapter>()).transpose()?.as_ref(),
            kind,
            HMODULE::default(),
            D3D11_CREATE_DEVICE_BGRA_SUPPORT,
            None,
            D3D11_SDK_VERSION,
            Some(&mut dev),
            None,
            None,
        )?;
    }
    dev.ok_or_else(|| windows::core::Error::from(windows::Win32::Foundation::E_FAIL))
}
