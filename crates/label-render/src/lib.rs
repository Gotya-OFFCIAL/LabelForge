//! Raster, PDF and TSPL rendering for label documents.
//!
//! All elements are laid out in millimetres. Rendering happens at the target
//! device resolution, so a 203 dpi printer gets exact printer dots rather than
//! a resampled screen image.

use base64::Engine;
use cosmic_text::{
    Align, Attrs, Buffer, Color as TextColor, Family, FontSystem, Metrics, Shaping, Style,
    SwashCache, Weight,
};
use label_barcode::{
    BarcodeSymbol, HexMatrix, QrMatrix, encode_1d, encode_datamatrix, encode_gs1_datamatrix,
    encode_qr, encode_rxing, encode_special,
};
use label_core::{
    BarcodeElement, Document, Element, ImageElement, LineElement, PathElement, QrElement,
    ResolveContext, ShapeElement, TableElement, TextElement, mm_to_px,
};
use printpdf::{Mm, Op, PdfDocument, PdfPage, PdfSaveOptions, Pt, RawImage, XObjectTransform};
use thiserror::Error;
use tiny_skia::{FillRule, Paint, PathBuilder, Pixmap, Rect, Stroke, Transform};

#[derive(Debug, Error)]
pub enum RenderError {
    #[error("barcode error: {0}")]
    Barcode(#[from] label_barcode::BarcodeError),
    #[error("image error: {0}")]
    Image(String),
    #[error("PDF error: {0}")]
    Pdf(String),
    #[error("I/O error: {0}")]
    Io(#[from] std::io::Error),
    #[error("layout error: {0}")]
    Layout(String),
}

/// A packed 1-bit image. `true`/1 means black, matching printer bitmaps after
/// inversion at the TSPL boundary.
#[derive(Debug, Clone)]
pub struct MonoImage {
    pub width: u32,
    pub height: u32,
    /// Row-major, most-significant bit first, 1 = black.
    pub data: Vec<u8>,
}

impl MonoImage {
    pub fn new(width: u32, height: u32) -> Self {
        let stride = width.div_ceil(8) as usize;
        Self {
            width,
            height,
            data: vec![0; stride * height as usize],
        }
    }

    pub fn stride(&self) -> usize {
        self.width.div_ceil(8) as usize
    }

    pub fn get(&self, x: u32, y: u32) -> bool {
        if x >= self.width || y >= self.height {
            return false;
        }
        let byte = self.data[(y as usize) * self.stride() + (x as usize / 8)];
        (byte & (0x80 >> (x % 8))) != 0
    }

    pub fn set(&mut self, x: u32, y: u32, black: bool) {
        if x >= self.width || y >= self.height {
            return;
        }
        let idx = (y as usize) * self.stride() + (x as usize / 8);
        let mask = 0x80 >> (x % 8);
        if black {
            self.data[idx] |= mask;
        } else {
            self.data[idx] &= !mask;
        }
    }

    pub fn invert_rows(&self) -> Vec<u8> {
        self.data.iter().map(|b| b ^ 0xFF).collect()
    }
}

/// Render the document to RGBA at `dpi`.
pub fn render_rgba(doc: &Document, dpi: f64) -> Result<image::RgbaImage, RenderError> {
    let values: std::collections::HashMap<String, String> = doc
        .variables
        .iter()
        .map(|v| (v.name.clone(), v.value.clone()))
        .collect();
    render_rgba_with_values(doc, dpi, &values)
}

/// Reusable renderer: keeps the font database and glyph cache alive across
/// rows, so a 100-row batch does not reload system fonts 100 times.
pub struct Renderer {
    fonts: FontSystem,
    swash: SwashCache,
}

impl Default for Renderer {
    fn default() -> Self {
        Self::new()
    }
}

impl Renderer {
    pub fn new() -> Self {
        Self {
            fonts: FontSystem::new(),
            swash: SwashCache::new(),
        }
    }

    pub fn render(
        &mut self,
        doc: &Document,
        dpi: f64,
        values: &std::collections::HashMap<String, String>,
    ) -> Result<image::RgbaImage, RenderError> {
        self.render_row(doc, dpi, values, 0)
    }

    /// Render a batch row. `{COUNTER}` starts at 1 for row 0.
    pub fn render_row(
        &mut self,
        doc: &Document,
        dpi: f64,
        values: &std::collections::HashMap<String, String>,
        row: usize,
    ) -> Result<image::RgbaImage, RenderError> {
        let ctx = ResolveContext::with_row(values, row);
        self.render_context(doc, dpi, &ctx)
    }

    /// Render with an explicit clock/variable context (keeps a whole batch on
    /// the same timestamp).
    pub fn render_context(
        &mut self,
        doc: &Document,
        dpi: f64,
        ctx: &ResolveContext<'_>,
    ) -> Result<image::RgbaImage, RenderError> {
        // Document variables are defaults; batch row values override them.
        let mut values =
            std::collections::HashMap::with_capacity(doc.variables.len() + ctx.values.len());
        for variable in &doc.variables {
            values.insert(variable.name.clone(), variable.value.clone());
        }
        values.extend(
            ctx.values
                .iter()
                .map(|(name, value)| (name.clone(), value.clone())),
        );
        let ctx = ResolveContext::at(&values, ctx.row, ctx.now);

        let width = doc.width_px(dpi);
        let height = doc.height_px(dpi);
        let mut pixmap = Pixmap::new(width, height).ok_or_else(|| {
            RenderError::Layout(format!("cannot allocate {width}x{height} pixmap"))
        })?;
        pixmap.fill(parse_color(&doc.page.bg).unwrap_or(tiny_skia::Color::WHITE));

        for element in &doc.elements {
            if element.base().hidden {
                continue;
            }
            draw_element(
                &mut pixmap,
                element,
                dpi,
                &mut self.fonts,
                &mut self.swash,
                &ctx,
            )?;
        }

        let data = pixmap.data().to_vec();
        image::RgbaImage::from_raw(width, height, data)
            .ok_or_else(|| RenderError::Layout("invalid RGBA buffer size".to_string()))
    }
}

pub fn render_rgba_with_values(
    doc: &Document,
    dpi: f64,
    values: &std::collections::HashMap<String, String>,
) -> Result<image::RgbaImage, RenderError> {
    Renderer::new().render(doc, dpi, values)
}

/// Render the document directly to a packed 1-bit image.
pub fn render_mono(doc: &Document, dpi: f64) -> Result<MonoImage, RenderError> {
    let rgba = render_rgba(doc, dpi)?;
    Ok(to_mono(&rgba, 140))
}

/// Convert an RGBA render to a 1-bit image using a luminance threshold.
pub fn to_mono(rgba: &image::RgbaImage, threshold: u8) -> MonoImage {
    let (width, height) = rgba.dimensions();
    let mut mono = MonoImage::new(width, height);
    for y in 0..height {
        for x in 0..width {
            let p = rgba.get_pixel(x, y);
            let lum = (0.2126 * p[0] as f32 + 0.7152 * p[1] as f32 + 0.0722 * p[2] as f32) as u8;
            if lum <= threshold && p[3] > 0 {
                mono.set(x, y, true);
            }
        }
    }
    mono
}

pub fn render_png(
    doc: &Document,
    dpi: f64,
    path: impl AsRef<std::path::Path>,
) -> Result<(), RenderError> {
    let rgba = render_rgba(doc, dpi)?;
    rgba.save(path)
        .map_err(|e| RenderError::Image(e.to_string()))?;
    Ok(())
}

/// Write a PDF with one page at the document's physical size. The page
/// contains a single 600-dpi raster image, which keeps text and barcode edges
/// deterministic for label printing.
pub fn render_pdf(
    doc: &Document,
    dpi: f64,
    path: impl AsRef<std::path::Path>,
) -> Result<(), RenderError> {
    let rgba = render_rgba(doc, dpi)?;
    let dynamic = image::DynamicImage::ImageRgba8(rgba);
    let raw = RawImage::from_dynamic_image(dynamic).map_err(RenderError::Pdf)?;
    let mut pdf = PdfDocument::new(&doc.name);
    let image_id = pdf.add_image(&raw);
    let ops = vec![Op::UseXobject {
        id: image_id,
        transform: XObjectTransform {
            translate_x: Some(Pt(0.0)),
            translate_y: Some(Pt(0.0)),
            dpi: Some(dpi as f32),
            ..Default::default()
        },
    }];
    let page = PdfPage::new(Mm(doc.page.w as f32), Mm(doc.page.h as f32), ops);
    let mut warnings = Vec::new();
    let bytes = pdf
        .with_pages(vec![page])
        .save(&PdfSaveOptions::default(), &mut warnings);
    std::fs::write(path, bytes)?;
    Ok(())
}

/// Minimal TSPL 1-bit job. This is the native path for TSC printers and can be
/// sent to a Windows spooler as RAW or to port 9100 over TCP.
pub fn render_tspl(
    doc: &Document,
    dpi: f64,
    gap_mm: f64,
    speed: f64,
    density: i32,
) -> Result<Vec<u8>, RenderError> {
    render_tspl_copies(doc, dpi, gap_mm, speed, density, 1)
}

pub fn render_tspl_copies(
    doc: &Document,
    dpi: f64,
    gap_mm: f64,
    speed: f64,
    density: i32,
    copies: u32,
) -> Result<Vec<u8>, RenderError> {
    let rgba = render_rgba(doc, dpi)?;
    let mono = to_mono(&rgba, 140);
    Ok(tspl_from_mono(
        doc, &mono, gap_mm, speed, density, copies, None,
    ))
}

/// TSPL job with an RFID EPC write (`RFID WRITE "EPC"`).
pub fn render_tspl_rfid(
    doc: &Document,
    dpi: f64,
    gap_mm: f64,
    speed: f64,
    density: i32,
    copies: u32,
    epc: &str,
) -> Result<Vec<u8>, RenderError> {
    let rgba = render_rgba(doc, dpi)?;
    let mono = to_mono(&rgba, 140);
    Ok(tspl_from_mono(
        doc,
        &mono,
        gap_mm,
        speed,
        density,
        copies,
        Some(epc),
    ))
}

/// TSPL job for one batch row with an explicit variable/clock context.
pub fn render_tspl_context(
    doc: &Document,
    dpi: f64,
    gap_mm: f64,
    speed: f64,
    density: i32,
    copies: u32,
    ctx: &ResolveContext<'_>,
) -> Result<Vec<u8>, RenderError> {
    let mut renderer = Renderer::new();
    let rgba = renderer.render_context(doc, dpi, ctx)?;
    let mono = to_mono(&rgba, 140);
    Ok(tspl_from_mono(
        doc, &mono, gap_mm, speed, density, copies, None,
    ))
}

fn tspl_from_mono(
    doc: &Document,
    mono: &MonoImage,
    gap_mm: f64,
    speed: f64,
    density: i32,
    copies: u32,
    epc: Option<&str>,
) -> Vec<u8> {
    let mut out = Vec::new();
    let header = format!(
        "SIZE {:.2} mm,{:.2} mm\r\nGAP {:.2} mm,0\r\nDIRECTION 1,0\r\nREFERENCE 0,0\r\nSPEED {:.1}\r\nDENSITY {}\r\nSET TEAR ON\r\nCLS\r\n",
        doc.page.w, doc.page.h, gap_mm, speed, density
    );
    out.extend_from_slice(header.as_bytes());
    if let Some(epc) = epc {
        out.extend_from_slice(format!("RFID WRITE \"EPC\", 0, \"{epc}\"\r\n").as_bytes());
    }
    let bytes_per_row = mono.width.div_ceil(8) as usize;
    out.extend_from_slice(format!("BITMAP 0,0,{}, {},0,", bytes_per_row, mono.height).as_bytes());
    out.extend_from_slice(&mono.invert_rows());
    out.extend_from_slice(format!("\r\nPRINT {},1\r\n", copies.max(1)).as_bytes());
    out
}

/// ZPL job. Native `^A0`/`^BC`/`^BQ`/`^GB` records are emitted for simple
/// elements; complex, rotated, colour or CJK elements fall back to an
/// overlaid `^GFA` raster so output remains faithful.
pub fn render_zpl(doc: &Document, dpi: f64, copies: u32) -> Result<Vec<u8>, RenderError> {
    let values = doc_values(doc);
    let ctx = ResolveContext::new(&values);
    zpl_native_from_ctx(doc, dpi, copies, &ctx, None)
}

/// ZPL job plus an RFID EPC write (`^RFW,H`).
pub fn render_zpl_rfid(
    doc: &Document,
    dpi: f64,
    copies: u32,
    epc: &str,
) -> Result<Vec<u8>, RenderError> {
    let values = doc_values(doc);
    let ctx = ResolveContext::new(&values);
    zpl_native_from_ctx(doc, dpi, copies, &ctx, Some(epc))
}

/// ZPL job for one batch row with an explicit variable/clock context.
pub fn render_zpl_context(
    doc: &Document,
    dpi: f64,
    copies: u32,
    ctx: &ResolveContext<'_>,
) -> Result<Vec<u8>, RenderError> {
    zpl_native_with_ctx(doc, dpi, copies, ctx, None)
}

/// ZPL context job plus an RFID EPC write.
pub fn render_zpl_context_rfid(
    doc: &Document,
    dpi: f64,
    copies: u32,
    ctx: &ResolveContext<'_>,
    epc: &str,
) -> Result<Vec<u8>, RenderError> {
    zpl_native_with_ctx(doc, dpi, copies, ctx, Some(epc))
}

/// EPL2 (Eltron) raster job. `GW` takes raw binary data with 1 = white and
/// 0 = black, so the packed mono rows are inverted just like TSPL.
pub fn render_epl(
    doc: &Document,
    dpi: f64,
    gap_mm: f64,
    speed: f64,
    density: i32,
    copies: u32,
) -> Result<Vec<u8>, RenderError> {
    let rgba = render_rgba(doc, dpi)?;
    let mono = to_mono(&rgba, 140);
    Ok(epl_from_mono(&mono, dpi, gap_mm, speed, density, copies))
}

/// EPL2 job for one batch row with an explicit variable/clock context.
#[allow(clippy::too_many_arguments)]
pub fn render_epl_context(
    doc: &Document,
    dpi: f64,
    gap_mm: f64,
    speed: f64,
    density: i32,
    copies: u32,
    ctx: &ResolveContext<'_>,
) -> Result<Vec<u8>, RenderError> {
    let mut renderer = Renderer::new();
    let rgba = renderer.render_context(doc, dpi, ctx)?;
    let mono = to_mono(&rgba, 140);
    Ok(epl_from_mono(&mono, dpi, gap_mm, speed, density, copies))
}

fn epl_from_mono(
    mono: &MonoImage,
    dpi: f64,
    gap_mm: f64,
    speed: f64,
    density: i32,
    copies: u32,
) -> Vec<u8> {
    let gap_dots = (gap_mm * dpi / label_core::MM_PER_INCH).round().max(0.0) as u32;
    let mut out = Vec::with_capacity(mono.data.len() + 128);
    out.extend_from_slice(
        format!(
            "N\r\nQ{},{}\r\nq{}\r\nS{:.0}\r\nD{}\r\nGW0,0,{},{}\r\n",
            mono.height,
            gap_dots,
            mono.width,
            speed.clamp(1.0, 6.0),
            density.clamp(0, 15),
            mono.stride(),
            mono.height
        )
        .as_bytes(),
    );
    out.extend_from_slice(&mono.invert_rows());
    out.extend_from_slice(format!("\r\nP{}\r\n", copies.max(1)).as_bytes());
    out
}

/// CPCL raster job for Zebra mobile/desktop printers. `EG` takes ASCII hex
/// data with 1 = black, the same polarity as ZPL `^GFA`.
pub fn render_cpcl(doc: &Document, dpi: f64, copies: u32) -> Result<Vec<u8>, RenderError> {
    let rgba = render_rgba(doc, dpi)?;
    let mono = to_mono(&rgba, 140);
    Ok(cpcl_from_mono(&mono, copies))
}

/// CPCL job for one batch row with an explicit variable/clock context.
pub fn render_cpcl_context(
    doc: &Document,
    dpi: f64,
    copies: u32,
    ctx: &ResolveContext<'_>,
) -> Result<Vec<u8>, RenderError> {
    let mut renderer = Renderer::new();
    let rgba = renderer.render_context(doc, dpi, ctx)?;
    let mono = to_mono(&rgba, 140);
    Ok(cpcl_from_mono(&mono, copies))
}

fn cpcl_from_mono(mono: &MonoImage, copies: u32) -> Vec<u8> {
    let mut out = String::with_capacity(mono.data.len() * 2 + 128);
    out.push_str(&format!(
        "! 0 200 200 {} {}\r\nPAGE-WIDTH {}\r\nEG {} {} 0 0 ",
        mono.height,
        copies.max(1),
        mono.width,
        mono.stride(),
        mono.height
    ));
    const HEX: &[u8; 16] = b"0123456789ABCDEF";
    for byte in &mono.data {
        out.push(HEX[(byte >> 4) as usize] as char);
        out.push(HEX[(byte & 0x0F) as usize] as char);
    }
    out.push_str("\r\nFORM\r\nPRINT\r\n");
    out.into_bytes()
}

/// IPL Direct Graphics job for Intermec printers. Each column is emitted as
/// an RLE transition command (`0x25` black-first / `0x26` white-first)
/// followed by End of Line; the job ends with End of Bitmap and `p` print.
pub fn render_ipl(doc: &Document, dpi: f64, copies: u32) -> Result<Vec<u8>, RenderError> {
    let rgba = render_rgba(doc, dpi)?;
    let mono = to_mono(&rgba, 140);
    Ok(ipl_from_mono(&mono, copies))
}

/// IPL job for one batch row with an explicit variable/clock context.
pub fn render_ipl_context(
    doc: &Document,
    dpi: f64,
    copies: u32,
    ctx: &ResolveContext<'_>,
) -> Result<Vec<u8>, RenderError> {
    let mut renderer = Renderer::new();
    let rgba = renderer.render_context(doc, dpi, ctx)?;
    let mono = to_mono(&rgba, 140);
    Ok(ipl_from_mono(&mono, copies))
}

/// DPL (Datamax) job. DPL has no arbitrary bitmap record, so the raster is
/// downloaded as an 8-bit BMP into module D and then placed with a `Y` image
/// record. `b` selects the non-flipped BMP layout used by Datamax printers.
pub fn render_dpl(
    doc: &Document,
    dpi: f64,
    speed: f64,
    density: i32,
    copies: u32,
) -> Result<Vec<u8>, RenderError> {
    let rgba = render_rgba(doc, dpi)?;
    let mono = to_mono(&rgba, 140);
    Ok(dpl_from_mono(&mono, speed, density, copies))
}

/// DPL job for one batch row with an explicit variable/clock context.
pub fn render_dpl_context(
    doc: &Document,
    dpi: f64,
    speed: f64,
    density: i32,
    copies: u32,
    ctx: &ResolveContext<'_>,
) -> Result<Vec<u8>, RenderError> {
    let mut renderer = Renderer::new();
    let rgba = renderer.render_context(doc, dpi, ctx)?;
    let mono = to_mono(&rgba, 140);
    Ok(dpl_from_mono(&mono, speed, density, copies))
}

fn dpl_from_mono(mono: &MonoImage, speed: f64, density: i32, copies: u32) -> Vec<u8> {
    const STX: u8 = 0x02;
    const NAME: &str = "LF";
    let bmp = bmp8_from_mono(mono);
    let mut out = Vec::with_capacity(bmp.len() + 128);
    // Module D, 8-bit BMP, image name terminated by CR.
    out.extend_from_slice(&[STX, b'I', b'D', b'b']);
    out.extend_from_slice(NAME.as_bytes());
    out.push(b'\r');
    out.extend_from_slice(&bmp);

    let speed_code = b'A' + (speed.clamp(1.0, 6.0).round() as u8 - 1);
    let heat = (density.clamp(0, 15) * 2) as u8;
    out.extend_from_slice(
        format!(
            "{}L\rD11\rP{}\rH{:02}\rQ{:04}\r1Y110000000000{NAME}\rE\r",
            STX as char,
            speed_code as char,
            heat,
            copies.max(1)
        )
        .as_bytes(),
    );
    out
}

/// Encode the packed mono image as an 8-bit BMP (2-colour palette, bottom-up
/// rows). DPL `b` expects this layout; 0 is black and 255 is white.
fn bmp8_from_mono(mono: &MonoImage) -> Vec<u8> {
    let width = mono.width as usize;
    let height = mono.height as usize;
    let stride = (width + 3) & !3;
    let image_size = stride * height;
    let file_size = 14 + 40 + 8 + image_size;
    let mut out = Vec::with_capacity(file_size);
    out.extend_from_slice(b"BM");
    out.extend_from_slice(&(file_size as u32).to_le_bytes());
    out.extend_from_slice(&0u32.to_le_bytes());
    out.extend_from_slice(&62u32.to_le_bytes());
    out.extend_from_slice(&40u32.to_le_bytes());
    out.extend_from_slice(&(width as i32).to_le_bytes());
    out.extend_from_slice(&(height as i32).to_le_bytes());
    out.extend_from_slice(&1u16.to_le_bytes());
    out.extend_from_slice(&8u16.to_le_bytes());
    out.extend_from_slice(&0u32.to_le_bytes());
    out.extend_from_slice(&(image_size as u32).to_le_bytes());
    out.extend_from_slice(&0i32.to_le_bytes());
    out.extend_from_slice(&0i32.to_le_bytes());
    out.extend_from_slice(&2u32.to_le_bytes());
    out.extend_from_slice(&2u32.to_le_bytes());
    out.extend_from_slice(&[0, 0, 0, 0, 255, 255, 255, 0]);
    for y in (0..height).rev() {
        let row_start = out.len();
        for x in 0..width {
            out.push(if mono.get(x as u32, y as u32) { 0 } else { 255 });
        }
        out.resize(row_start + stride, 0);
    }
    out
}
fn push_ipl_number(out: &mut Vec<u8>, value: u32) {
    if value <= 127 {
        out.push(0x80 | value as u8);
    } else {
        out.push(0x40 | ((value >> 7) & 0x3F) as u8);
        out.push(0x80 | (value & 0x7F) as u8);
    }
}

fn ipl_from_mono(mono: &MonoImage, copies: u32) -> Vec<u8> {
    let mut out = Vec::with_capacity(mono.data.len() / 4 + 64);
    // Enter Direct Graphics mode (RLE, 8 bits/byte) and origin (0,0).
    out.extend_from_slice(&[0x1B, 0x67, 0x30, 0x21, 0x80, 0x80]);
    if mono.height > 0 {
        for x in 0..mono.width {
            let mut runs = Vec::new();
            let mut y = mono.height;
            let mut current = mono.get(x, mono.height - 1);
            let mut run = 0u32;
            while y > 0 {
                y -= 1;
                let pixel = mono.get(x, y);
                if pixel == current {
                    run += 1;
                } else {
                    runs.push(run);
                    current = pixel;
                    run = 1;
                }
            }
            runs.push(run);
            out.push(if mono.get(x, mono.height - 1) {
                0x25
            } else {
                0x26
            });
            for run in runs {
                push_ipl_number(&mut out, run);
            }
            out.push(0x22);
        }
    }
    out.push(0x28);
    out.extend(std::iter::repeat_n(0x70, copies.max(1) as usize)); // Pages, Print
    out
}

#[cfg(test)]
mod dpl_tests {
    use super::*;

    #[test]
    fn bmp_header_and_rows_match_mono_image() {
        let mut mono = MonoImage::new(10, 3);
        mono.set(0, 0, true);
        mono.set(9, 2, true);
        let bmp = bmp8_from_mono(&mono);
        assert_eq!(&bmp[0..2], b"BM");
        assert_eq!(
            u32::from_le_bytes(bmp[2..6].try_into().unwrap()) as usize,
            bmp.len()
        );
        assert_eq!(u32::from_le_bytes(bmp[10..14].try_into().unwrap()), 62);
        assert_eq!(i32::from_le_bytes(bmp[18..22].try_into().unwrap()), 10);
        assert_eq!(i32::from_le_bytes(bmp[22..26].try_into().unwrap()), 3);
        assert_eq!(u16::from_le_bytes(bmp[28..30].try_into().unwrap()), 8);
        // Bottom-up: last encoded row is y=0, first pixel black; y=2 x=9 black.
        let stride = 12;
        let data = &bmp[62..];
        // Rows are bottom-up: encoded row 0 is y=2, encoded row 2 is y=0.
        assert_eq!(data[9], 0);
        assert_eq!(data[2 * stride], 0);
        assert_eq!(data[stride + 4], 255);
    }

    #[test]
    fn dpl_job_downloads_bmp_and_places_image() {
        let mut mono = MonoImage::new(8, 2);
        mono.set(1, 1, true);
        let job = dpl_from_mono(&mono, 4.0, 8, 2);
        assert_eq!(&job[0..4], &[0x02, b'I', b'D', b'b']);
        let bmp_start = job.iter().position(|&b| b == b'B').unwrap();
        assert_eq!(&job[bmp_start..bmp_start + 2], b"BM");
        let text = String::from_utf8_lossy(&job[bmp_start + bmp8_from_mono(&mono).len()..]);
        assert!(text.contains("\u{2}L\rD11\rPD\rH16\rQ0002\r1Y110000000000LF\rE\r"));
    }
}

#[cfg(test)]
mod zpl_tests {
    use super::*;

    fn native_doc(text: &str) -> Document {
        Document::from_json_str(&format!(
            r##"{{
                "name": "native",
                "page": {{ "w": 50, "h": 30, "bg": "#FFFFFF", "printRotate": "auto" }},
                "elements": [
                    {{ "type": "shape", "id": "s", "x": 0, "y": 0, "w": 50, "h": 30,
                       "shape": "rect", "stroke": "#000000", "strokeW": 0.4 }},
                    {{ "type": "text", "id": "t", "x": 2, "y": 2, "w": 30, "h": 8,
                       "html": "{text}", "font": "Arial", "size": 12, "bold": false,
                       "align": "left", "valign": "top", "wrap": false }},
                    {{ "type": "barcode", "id": "b", "x": 2, "y": 12, "w": 30, "h": 10,
                       "format": "CODE128", "value": "ABC123", "showText": false }},
                    {{ "type": "qr", "id": "q", "x": 36, "y": 12, "w": 12, "h": 12,
                       "value": "https://example.com", "ecc": "M" }}
                ]
            }}"##
        ))
        .unwrap()
    }

    fn two_d_doc() -> Document {
        Document::from_json_str(
            r##"{
                "name": "2d",
                "page": {"w": 70, "h": 40, "bg": "#FFFFFF", "printRotate": "auto"},
                "elements": [
                    {"type": "barcode", "id": "dm", "x": 2, "y": 2, "w": 20, "h": 20,
                     "format": "DATAMATRIX", "value": "TEST123", "showText": false, "color": "#000000"},
                    {"type": "barcode", "id": "pdf", "x": 24, "y": 2, "w": 40, "h": 18,
                     "format": "PDF417", "value": "PDF417 TEST", "showText": false, "color": "#000000"},
                    {"type": "barcode", "id": "maxi", "x": 2, "y": 24, "w": 20, "h": 14,
                     "format": "MAXICODE", "value": "MAXICODE TEST 123", "showText": false, "color": "#000000"}
                ],
                "variables": []
            }"##,
        )
        .unwrap()
    }
    #[test]
    fn zpl_native_uses_text_barcode_qr_and_shape_records() {
        let job = render_zpl(&native_doc("HELLO"), 203.0, 2).unwrap();
        let text = String::from_utf8(job).unwrap();
        assert!(text.contains("^A0N,"));
        assert!(text.contains("^BCN,"));
        assert!(text.contains("^BQN,2,"));
        assert!(text.contains("^GB"));
        assert!(text.contains("^PQ2"));
        assert!(!text.contains("^GFA,"));
    }

    #[test]
    fn zpl_native_uses_datamatrix_pdf417_maxicode_records() {
        let job = render_zpl(&two_d_doc(), 203.0, 1).unwrap();
        let text = String::from_utf8(job).unwrap();
        assert!(text.contains("^BXN,"));
        assert!(text.contains("^B7N,"));
        assert!(text.contains("^BD4,1,1"));
        assert!(!text.contains("^GFA,"));
    }

    #[test]
    fn zpl_native_falls_back_for_cjk_text() {
        let job = render_zpl(&native_doc("中文"), 203.0, 1).unwrap();
        let text = String::from_utf8(job).unwrap();
        assert!(text.contains("^GFA,"));
    }

    #[test]
    fn zpl_native_falls_back_for_rotation() {
        let mut doc = native_doc("HELLO");
        if let Some(element) = doc.elements.first_mut() {
            element.base_mut().rot = 12.0;
        }
        let text = String::from_utf8(render_zpl(&doc, 203.0, 1).unwrap()).unwrap();
        assert!(text.contains("^GFA,"));
    }

    #[test]
    fn zpl_context_resolves_batch_values() {
        let mut values = std::collections::HashMap::new();
        values.insert("MODEL".to_string(), "ZPL-42".to_string());
        let ctx = ResolveContext::new(&values);
        let job = render_zpl_context(&native_doc("{MODEL}"), 203.0, 1, &ctx).unwrap();
        let text = String::from_utf8(job).unwrap();
        assert!(text.contains("^FDZPL-42^FS"));
    }
}

fn doc_values(doc: &Document) -> std::collections::HashMap<String, String> {
    doc.variables
        .iter()
        .map(|variable| (variable.name.clone(), variable.value.clone()))
        .collect()
}

fn zpl_native_with_ctx(
    doc: &Document,
    dpi: f64,
    copies: u32,
    ctx: &ResolveContext<'_>,
    epc: Option<&str>,
) -> Result<Vec<u8>, RenderError> {
    let mut values = doc_values(doc);
    values.extend(
        ctx.values
            .iter()
            .map(|(name, value)| (name.clone(), value.clone())),
    );
    let merged = ResolveContext::at(&values, ctx.row, ctx.now);
    zpl_native_from_ctx(doc, dpi, copies, &merged, epc)
}

fn zpl_native_from_ctx(
    doc: &Document,
    dpi: f64,
    copies: u32,
    ctx: &ResolveContext<'_>,
    epc: Option<&str>,
) -> Result<Vec<u8>, RenderError> {
    let page_w = doc.width_px(dpi);
    let page_h = doc.height_px(dpi);
    let background = parse_color(&doc.page.bg).unwrap_or(tiny_skia::Color::WHITE);
    if !is_white_colour(background) {
        let rgba = Renderer::new().render_context(doc, dpi, ctx)?;
        let mono = to_mono(&rgba, 140);
        return Ok(zpl_from_mono(&mono, copies, epc));
    }

    let mut out = String::with_capacity(4096);
    out.push_str(&format!("^XA\n^CI28\n^PW{page_w}\n^LL{page_h}\n^LH0,0\n"));
    let mut fallback = Vec::new();
    for element in &doc.elements {
        if element.base().hidden {
            continue;
        }
        match zpl_native_element(element, dpi, ctx) {
            Some(commands) => out.push_str(&commands),
            None => fallback.push(element.clone()),
        }
    }
    if !fallback.is_empty() {
        let mut fallback_doc = doc.clone();
        fallback_doc.elements = fallback;
        fallback_doc.page.bg = "#FFFFFF".to_string();
        let rgba = Renderer::new().render_context(&fallback_doc, dpi, ctx)?;
        let mono = to_mono(&rgba, 140);
        append_gfa(&mut out, &mono);
    }
    if let Some(epc) = epc {
        out.push_str("^RFW,H^FD");
        out.push_str(epc);
        out.push_str("^FS\n");
    }
    out.push_str(&format!("^PQ{}\n^XZ\n", copies.max(1)));
    Ok(out.into_bytes())
}

fn zpl_native_element(element: &Element, dpi: f64, ctx: &ResolveContext<'_>) -> Option<String> {
    let base = element.base();
    if base.rot.abs() > 0.01 || base.flip_h || base.flip_v {
        return None;
    }
    match element {
        Element::Text(text) => zpl_native_text(text, dpi, ctx),
        Element::Barcode(barcode) => zpl_native_barcode(barcode, dpi, ctx),
        Element::Qr(qr) => zpl_native_qr(qr, dpi, ctx),
        Element::Shape(shape) => zpl_native_shape(shape, dpi),
        Element::Line(line) => zpl_native_line(line, dpi),
        Element::Image(_) | Element::Path(_) | Element::Table(_) => None,
    }
}

fn zpl_native_text(element: &TextElement, dpi: f64, ctx: &ResolveContext<'_>) -> Option<String> {
    if element.html.contains('<')
        || element.bold
        || element.italic
        || element.underline
        || element.fit
        || element.letter_spacing.abs() > 0.001
        || !element.dir.eq_ignore_ascii_case("auto")
        || !is_black_colour(&element.color)
        || element
            .fill
            .as_deref()
            .is_some_and(|colour| !is_white_colour_str(colour))
        || element.stroke.is_some()
    {
        return None;
    }
    let text = ctx.resolve(&element.html);
    if text.is_empty() {
        return Some(String::new());
    }
    if !zpl_safe_text(&text) {
        return None;
    }
    let font_size = (element.size * dpi / 72.0).max(1.0) as f32;
    let height = font_size.round().max(1.0) as u32;
    let width = (font_size * 0.56).round().max(1.0) as u32;
    let box_x = mm_to_px(element.base.x, dpi) as f32;
    let box_y = mm_to_px(element.base.y, dpi) as f32;
    let box_w = mm_to_px(element.base.w, dpi) as f32;
    let box_h = mm_to_px(element.base.h, dpi) as f32;
    let pad = [
        px(element.pad[0], dpi),
        px(element.pad[1], dpi),
        px(element.pad[2], dpi),
        px(element.pad[3], dpi),
    ];
    let inner_w = (box_w - pad[1] - pad[3]).max(1.0);
    let inner_h = (box_h - pad[0] - pad[2]).max(1.0);
    let line_height = if element.line_height > 0.0 {
        font_size * element.line_height as f32
    } else {
        font_size * 1.25
    };
    let lines = (inner_h / line_height.max(1.0)).floor().max(1.0) as u32;
    let justify = match element.align.as_str() {
        "center" => "C",
        "right" => "R",
        _ => "L",
    };
    let y = match element.valign.as_str() {
        "middle" => box_y + pad[0] + (inner_h - lines as f32 * line_height) * 0.5,
        "bottom" => box_y + pad[0] + (inner_h - lines as f32 * line_height).max(0.0),
        _ => box_y + pad[0],
    };
    let mut out = format!(
        "^FO{:.0},{:.0}^A0N,{height},{width}",
        box_x + pad[3],
        y.max(0.0)
    );
    if element.wrap || justify != "L" || element.valign != "top" {
        out.push_str(&format!("^FB{:.0},{lines},0,{justify},0", inner_w.max(1.0)));
    }
    out.push_str("^FD");
    out.push_str(&text);
    out.push_str("^FS\n");
    Some(out)
}

fn zpl_native_barcode(
    element: &BarcodeElement,
    dpi: f64,
    ctx: &ResolveContext<'_>,
) -> Option<String> {
    if !is_black_colour(&element.color) {
        return None;
    }
    let format = element
        .format
        .trim()
        .to_ascii_uppercase()
        .replace(['-', ' '], "");
    if format == "DATAMATRIX" || format == "PDF417" || format.starts_with("MAXICODE") {
        return zpl_native_2d_barcode(element, &format, dpi, ctx);
    }
    let command = match format.as_str() {
        "CODE128" => "BC",
        "CODE39" => "B3",
        "CODE93" => "BA",
        "CODE11" => "B1",
        "CODABAR" => "BK",
        "EAN13" => "BE",
        "EAN8" => "B8",
        "UPCA" => "BU",
        "ITF" => "B2",
        _ => return None,
    };
    let value = ctx.resolve(&element.value);
    if value.is_empty() || !zpl_safe_text(&value) {
        return None;
    }
    let bits = encode_1d(&element.format, &value).ok()?;
    if bits.is_empty() {
        return None;
    }
    let rect_w = mm_to_px(element.base.w, dpi).max(1.0);
    let rect_h = mm_to_px(element.base.h, dpi).max(1.0);
    let text_h = if element.show_text {
        element.text_size * dpi / 72.0 + px(1.0, dpi) as f64
    } else {
        0.0
    };
    let bar_h = (rect_h - text_h).max(1.0);
    let module = (rect_w / bits.len() as f64).floor().clamp(1.0, 10.0) as u32;
    let x = mm_to_px(element.base.x, dpi).round();
    let y = mm_to_px(element.base.y, dpi).round();
    let interp = if element.show_text { "Y" } else { "N" };
    let command = match command {
        "B3" => format!("^B3N,N,{bar_h:.0},{interp},N"),
        "BA" => format!("^BAN,{bar_h:.0},{interp},N"),
        "B1" => format!("^B1N,{bar_h:.0},{interp},N"),
        "BK" => format!("^BKN,{bar_h:.0},{interp},N,N"),
        "BE" => format!("^BEN,{bar_h:.0},{interp},N"),
        "B8" => format!("^B8N,{bar_h:.0},{interp},N"),
        "BU" => format!("^BUN,{bar_h:.0},{interp},N"),
        "B2" => format!("^B2N,{bar_h:.0},{interp},N"),
        _ => format!("^BCN,{bar_h:.0},{interp},N,N"),
    };
    Some(format!(
        "^FO{x:.0},{y:.0}^BY{module},2,{bar_h:.0}{command}^FD{value}^FS\n"
    ))
}

fn zpl_native_2d_barcode(
    element: &BarcodeElement,
    format: &str,
    dpi: f64,
    ctx: &ResolveContext<'_>,
) -> Option<String> {
    if element.show_text || !is_black_colour(&element.color) {
        return None;
    }
    let value = ctx.resolve(&element.value);
    if value.is_empty() || !zpl_safe_text(&value) {
        return None;
    }
    let rect_w = mm_to_px(element.base.w, dpi).max(1.0);
    let rect_h = mm_to_px(element.base.h, dpi).max(1.0);
    let x = mm_to_px(element.base.x, dpi).round();
    let y = mm_to_px(element.base.y, dpi).round();
    if format == "DATAMATRIX" {
        let matrix = encode_datamatrix(&value).ok()?;
        let module = (rect_w.min(rect_h) / (matrix.width.max(matrix.height) + 4) as f64)
            .floor()
            .clamp(1.0, 10.0) as u32;
        return Some(format!("^FO{x:.0},{y:.0}^BXN,{module},200^FD{value}^FS\n"));
    }
    if format == "PDF417" {
        encode_rxing("PDF417", &value).ok()?;
        let row_h = (rect_h / 20.0).floor().clamp(1.0, 20.0) as u32;
        return Some(format!(
            "^FO{x:.0},{y:.0}^BY2,2,{rect_h:.0}^B7N,{row_h},3^FD{value}^FS\n"
        ));
    }
    let mode = match format {
        "MAXICODE2" => 2,
        "MAXICODE3" => 3,
        "MAXICODE5" => 5,
        "MAXICODE6" => 6,
        _ => 4,
    };
    encode_special(format, &value).ok()??;
    Some(format!("^FO{x:.0},{y:.0}^BD{mode},1,1^FD{value}^FS\n"))
}

fn zpl_native_qr(element: &QrElement, dpi: f64, ctx: &ResolveContext<'_>) -> Option<String> {
    if !is_black_colour(&element.color) {
        return None;
    }
    let value = ctx.resolve(&element.value);
    if value.is_empty() || !zpl_safe_text(&value) {
        return None;
    }
    let ecc = element.ecc.trim().to_ascii_uppercase();
    let ecc = match ecc.as_str() {
        "L" | "M" | "Q" | "H" => ecc,
        _ => "M".to_string(),
    };
    let matrix = encode_qr(&value, &ecc).ok()?;
    let rect_w = mm_to_px(element.base.w, dpi).max(1.0);
    let rect_h = mm_to_px(element.base.h, dpi).max(1.0);
    let magnitude = (rect_w.min(rect_h) / (matrix.width + 8) as f64)
        .floor()
        .clamp(1.0, 10.0) as u32;
    let x = mm_to_px(element.base.x, dpi).round();
    let y = mm_to_px(element.base.y, dpi).round();
    Some(format!(
        "^FO{x:.0},{y:.0}^BQN,2,{magnitude}^FD{ecc}A,{value}^FS\n"
    ))
}

fn zpl_native_shape(element: &ShapeElement, dpi: f64) -> Option<String> {
    if element.radius > 0.01 || element.dash.is_some() {
        return None;
    }
    let fill = element.fill.as_deref().and_then(parse_color);
    let stroke = element.stroke.as_deref().and_then(parse_color);
    if fill.is_some_and(|colour| !is_black_colour_value(colour) && !is_white_colour(colour)) {
        return None;
    }
    if fill.is_none() && stroke.is_none() {
        return Some(String::new());
    }
    let x = mm_to_px(element.base.x, dpi).round();
    let y = mm_to_px(element.base.y, dpi).round();
    let w = mm_to_px(element.base.w, dpi).max(1.0);
    let h = mm_to_px(element.base.h, dpi).max(1.0);
    let filled = fill.is_some_and(is_black_colour_value);
    let stroke_black = stroke.is_some_and(is_black_colour_value);
    if !filled && !stroke_black {
        return Some(String::new());
    }
    let thickness = if filled {
        w.min(h).max(1.0)
    } else {
        px(element.stroke_w, dpi).max(1.0) as f64
    };
    match element.shape.as_str() {
        "ellipse" => Some(format!(
            "^FO{x:.0},{y:.0}^GE{w:.0},{h:.0},{thickness:.0},B^FS\n"
        )),
        _ => Some(format!(
            "^FO{x:.0},{y:.0}^GB{w:.0},{h:.0},{thickness:.0},B^FS\n"
        )),
    }
}

fn zpl_native_line(element: &LineElement, dpi: f64) -> Option<String> {
    if !is_black_colour(&element.stroke) || element.dash.is_some() {
        return None;
    }
    let x1 = mm_to_px(element.x1, dpi);
    let y1 = mm_to_px(element.y1, dpi);
    let x2 = mm_to_px(element.x2, dpi);
    let y2 = mm_to_px(element.y2, dpi);
    let thickness = px(element.stroke_w, dpi).max(1.0);
    if (y2 - y1).abs() < 0.01 {
        let x = x1.min(x2);
        let width = (x2 - x1).abs().max(1.0);
        Some(format!(
            "^FO{x:.0},{y1:.0}^GB{width:.0},{thickness:.0},{thickness:.0},B^FS\n"
        ))
    } else if (x2 - x1).abs() < 0.01 {
        let y = y1.min(y2);
        let height = (y2 - y1).abs().max(1.0);
        Some(format!(
            "^FO{x1:.0},{y:.0}^GB{thickness:.0},{height:.0},{thickness:.0},B^FS\n"
        ))
    } else {
        None
    }
}

fn zpl_safe_text(text: &str) -> bool {
    text.chars()
        .all(|ch| ch == ' ' || ('!'..='~').contains(&ch))
        && !text.contains('^')
        && !text.contains('~')
}

fn is_black_colour(value: &str) -> bool {
    parse_color(value).is_some_and(is_black_colour_value)
}

fn is_black_colour_value(colour: tiny_skia::Color) -> bool {
    colour.red() < 0.2 && colour.green() < 0.2 && colour.blue() < 0.2 && colour.alpha() > 0.5
}

fn is_white_colour(colour: tiny_skia::Color) -> bool {
    colour.red() > 0.95 && colour.green() > 0.95 && colour.blue() > 0.95
}

fn is_white_colour_str(value: &str) -> bool {
    parse_color(value).is_some_and(is_white_colour)
}

fn append_gfa(out: &mut String, mono: &MonoImage) {
    let stride = mono.stride();
    let total = stride * mono.height as usize;
    out.push_str(&format!("^FO0,0^GFA,{total},{total},{stride},"));
    const HEX: &[u8; 16] = b"0123456789ABCDEF";
    for byte in &mono.data {
        out.push(HEX[(byte >> 4) as usize] as char);
        out.push(HEX[(byte & 0x0F) as usize] as char);
    }
    out.push('\n');
}

fn zpl_from_mono(mono: &MonoImage, copies: u32, epc: Option<&str>) -> Vec<u8> {
    let mut out = String::with_capacity(mono.data.len() * 2 + 128);
    out.push_str(&format!(
        "^XA\n^CI28\n^PW{}\n^LL{}\n^LH0,0\n",
        mono.width, mono.height
    ));
    append_gfa(&mut out, mono);
    if let Some(epc) = epc {
        out.push_str("^RFW,H^FD");
        out.push_str(epc);
        out.push_str("^FS\n");
    }
    out.push_str(&format!("^PQ{}\n^XZ\n", copies.max(1)));
    out.into_bytes()
}

fn draw_element(
    pixmap: &mut Pixmap,
    element: &Element,
    dpi: f64,
    fonts: &mut FontSystem,
    swash: &mut SwashCache,
    ctx: &ResolveContext<'_>,
) -> Result<(), RenderError> {
    let base = element.base();
    let flip_x = if base.flip_h { -1.0 } else { 1.0 };
    let flip_y = if base.flip_v { -1.0 } else { 1.0 };
    if base.rot.abs() > 0.01 || base.flip_h || base.flip_v {
        let mut temp = Pixmap::new(pixmap.width(), pixmap.height())
            .ok_or_else(|| RenderError::Layout("cannot allocate rotation layer".to_string()))?;
        draw_element_raw(&mut temp, element, dpi, fonts, swash, ctx)?;
        let cx = px(base.x + base.w / 2.0, dpi);
        let cy = px(base.y + base.h / 2.0, dpi);
        let mut transform = Transform::default();
        transform = transform.pre_translate(cx, cy);
        transform = transform.pre_concat(Transform::from_rotate(base.rot as f32));
        transform = transform.pre_concat(Transform::from_scale(flip_x, flip_y));
        transform = transform.pre_translate(-cx, -cy);
        pixmap.draw_pixmap(
            0,
            0,
            temp.as_ref(),
            &tiny_skia::PixmapPaint::default(),
            transform,
            None,
        );
        Ok(())
    } else {
        draw_element_raw(pixmap, element, dpi, fonts, swash, ctx)
    }
}

fn draw_element_raw(
    pixmap: &mut Pixmap,
    element: &Element,
    dpi: f64,
    fonts: &mut FontSystem,
    swash: &mut SwashCache,
    ctx: &ResolveContext<'_>,
) -> Result<(), RenderError> {
    match element {
        Element::Text(e) => draw_text(pixmap, e, dpi, fonts, swash, ctx),
        Element::Shape(e) => draw_shape(pixmap, e, dpi),
        Element::Line(e) => draw_line(pixmap, e, dpi),
        Element::Barcode(e) => draw_barcode(pixmap, e, dpi, fonts, swash, ctx),
        Element::Qr(e) => draw_qr(pixmap, e, dpi, ctx),
        Element::Image(e) => draw_image(pixmap, e, dpi, ctx),
        Element::Path(e) => draw_path(pixmap, e, dpi),
        Element::Table(e) => draw_table(pixmap, e, dpi, fonts, swash, ctx),
    }
}

fn draw_table(
    pixmap: &mut Pixmap,
    e: &TableElement,
    dpi: f64,
    fonts: &mut FontSystem,
    swash: &mut SwashCache,
    ctx: &ResolveContext<'_>,
) -> Result<(), RenderError> {
    let Some(rect) = rect_for(&e.base, dpi) else {
        return Ok(());
    };
    if e.columns.is_empty() {
        return Ok(());
    }
    let row_count = e.rows.len() + usize::from(e.header);
    if row_count == 0 {
        return Ok(());
    }
    let cols = e.columns.len();
    let mut widths: Vec<f32> = e.columns.iter().map(|column| column.width as f32).collect();
    let specified: f32 = widths.iter().filter(|width| **width > 0.0).sum();
    let auto_count = widths.iter().filter(|width| **width <= 0.0).count();
    if specified <= 0.01 {
        let equal = e.base.w as f32 / cols as f32;
        widths.fill(equal);
    } else if auto_count > 0 {
        let remaining = ((e.base.w as f32 - specified).max(0.0)) / auto_count as f32;
        for width in &mut widths {
            if *width <= 0.0 {
                *width = remaining;
            }
        }
    } else if (specified - e.base.w as f32).abs() > 0.01 {
        let scale = e.base.w as f32 / specified;
        for width in &mut widths {
            *width *= scale;
        }
    }
    let row_height = if e.row_height > 0.0 {
        e.row_height as f32
    } else {
        e.base.h as f32 / row_count as f32
    };
    let grid = e.grid.as_deref().and_then(parse_color);
    let line_width = px(0.12, dpi).max(0.4);

    if e.header
        && let Some(fill) = e.header_fill.as_deref().and_then(parse_color)
        && let Some(header) = Rect::from_xywh(
            rect.left(),
            rect.top(),
            rect.width(),
            px(row_height as f64, dpi),
        )
    {
        fill_rect(pixmap, header, fill);
    }

    if let Some(color) = grid {
        let mut x = e.base.x as f32;
        for width in &widths {
            if let Some(line) =
                Rect::from_xywh(px(x as f64, dpi), rect.top(), line_width, rect.height())
            {
                fill_rect(pixmap, line, color);
            }
            x += width;
        }
        if let Some(line) =
            Rect::from_xywh(px(x as f64, dpi), rect.top(), line_width, rect.height())
        {
            fill_rect(pixmap, line, color);
        }
        for row in 0..=row_count {
            let y = e.base.y as f32 + row as f32 * row_height;
            if let Some(line) =
                Rect::from_xywh(rect.left(), px(y as f64, dpi), rect.width(), line_width)
            {
                fill_rect(pixmap, line, color);
            }
        }
    }

    let pad = e.pad.max(0.0) as f32;
    for row in 0..row_count {
        let header = e.header && row == 0;
        let cells = if header {
            None
        } else {
            Some(&e.rows[row - usize::from(e.header)])
        };
        let mut x = e.base.x as f32;
        for (col, width) in widths.iter().enumerate() {
            let width = *width;
            let text = match cells {
                None => e.columns[col].title.as_str(),
                Some(cells) => cells.get(col).map(String::as_str).unwrap_or(""),
            };
            let text = ctx.resolve(text);
            let cell_w = (width - pad * 2.0).max(0.1) as f64;
            let cell_h = (row_height - pad * 2.0).max(0.1) as f64;
            if !text.trim().is_empty() {
                let text_element = TextElement {
                    base: label_core::ElementBase {
                        id: e.base.id.clone(),
                        x: (x + pad) as f64,
                        y: (e.base.y as f32 + row as f32 * row_height + pad) as f64,
                        w: cell_w,
                        h: cell_h,
                        ..Default::default()
                    },
                    html: text,
                    font: e.font.clone(),
                    size: e.size,
                    color: e.color.clone(),
                    bold: header && e.header_bold,
                    italic: false,
                    underline: false,
                    align: "left".to_string(),
                    dir: "auto".to_string(),
                    valign: "middle".to_string(),
                    line_height: 0.0,
                    letter_spacing: 0.0,
                    pad: [0.0, 0.0, 0.0, 0.0],
                    wrap: true,
                    fit: true,
                    fill: None,
                    stroke: None,
                    stroke_w: 0.0,
                    radius: 0.0,
                };
                draw_text(pixmap, &text_element, dpi, fonts, swash, ctx)?;
            }
            x += width;
        }
    }
    Ok(())
}

fn px(v: f64, dpi: f64) -> f32 {
    mm_to_px(v, dpi) as f32
}

fn parse_color(value: &str) -> Option<tiny_skia::Color> {
    let value = value.trim();
    if value.is_empty()
        || value.eq_ignore_ascii_case("none")
        || value.eq_ignore_ascii_case("transparent")
    {
        return None;
    }
    if let Some(hex) = value.strip_prefix('#') {
        return match hex.len() {
            3 => {
                let r = u8::from_str_radix(&hex[0..1].repeat(2), 16).ok()?;
                let g = u8::from_str_radix(&hex[1..2].repeat(2), 16).ok()?;
                let b = u8::from_str_radix(&hex[2..3].repeat(2), 16).ok()?;
                Some(tiny_skia::Color::from_rgba8(r, g, b, 255))
            }
            6 => {
                let r = u8::from_str_radix(&hex[0..2], 16).ok()?;
                let g = u8::from_str_radix(&hex[2..4], 16).ok()?;
                let b = u8::from_str_radix(&hex[4..6], 16).ok()?;
                Some(tiny_skia::Color::from_rgba8(r, g, b, 255))
            }
            8 => {
                let r = u8::from_str_radix(&hex[0..2], 16).ok()?;
                let g = u8::from_str_radix(&hex[2..4], 16).ok()?;
                let b = u8::from_str_radix(&hex[4..6], 16).ok()?;
                let a = u8::from_str_radix(&hex[6..8], 16).ok()?;
                Some(tiny_skia::Color::from_rgba8(r, g, b, a))
            }
            _ => None,
        };
    }
    match value.to_ascii_lowercase().as_str() {
        "black" => Some(tiny_skia::Color::BLACK),
        "white" => Some(tiny_skia::Color::WHITE),
        "red" => Some(tiny_skia::Color::from_rgba8(255, 0, 0, 255)),
        "green" => Some(tiny_skia::Color::from_rgba8(0, 128, 0, 255)),
        "blue" => Some(tiny_skia::Color::from_rgba8(0, 0, 255, 255)),
        _ => None,
    }
}

fn rect_for(e: &label_core::ElementBase, dpi: f64) -> Option<Rect> {
    Rect::from_xywh(px(e.x, dpi), px(e.y, dpi), px(e.w, dpi), px(e.h, dpi))
}

fn fill_rect(pixmap: &mut Pixmap, rect: Rect, color: tiny_skia::Color) {
    let mut paint = Paint::default();
    paint.set_color(color);
    paint.anti_alias = true;
    pixmap.fill_rect(rect, &paint, Transform::identity(), None);
}

fn stroke_rect(pixmap: &mut Pixmap, rect: Rect, color: tiny_skia::Color, width: f32) {
    let mut pb = PathBuilder::new();
    pb.push_rect(rect);
    if let Some(path) = pb.finish() {
        let mut paint = Paint::default();
        paint.set_color(color);
        paint.anti_alias = true;
        let stroke = Stroke {
            width: width.max(0.05),
            ..Default::default()
        };
        pixmap.stroke_path(&path, &paint, &stroke, Transform::identity(), None);
    }
}

#[derive(Clone, Copy, Default)]
struct RichStyle {
    bold: bool,
    italic: bool,
    underline: bool,
}

fn parse_rich_html(html: &str) -> Vec<(String, RichStyle)> {
    let mut spans = Vec::new();
    let mut text = String::new();
    let mut style = RichStyle::default();
    let mut chars = html.chars().peekable();
    while let Some(ch) = chars.next() {
        if ch != '<' {
            text.push(ch);
            continue;
        }
        if !text.is_empty() {
            spans.push((std::mem::take(&mut text), style));
        }
        let mut tag = String::new();
        for c in chars.by_ref() {
            if c == '>' {
                break;
            }
            tag.push(c);
        }
        let tag = tag.trim().to_ascii_lowercase();
        if tag == "br" || tag == "br/" {
            text.push('\n');
            continue;
        }
        let closing = tag.starts_with('/');
        let name = tag
            .trim_start_matches('/')
            .split_whitespace()
            .next()
            .unwrap_or_default();
        let delta = if closing { -1 } else { 1 };
        match name {
            "b" | "strong" => style.bold = delta > 0,
            "i" | "em" => style.italic = delta > 0,
            "u" => style.underline = delta > 0,
            _ => {}
        }
    }
    if !text.is_empty() {
        spans.push((text, style));
    }
    spans
}

fn styled_attrs<'a>(base: &Attrs<'a>, style: RichStyle) -> Attrs<'a> {
    base.clone()
        .weight(if style.bold {
            Weight::BOLD
        } else {
            Weight::NORMAL
        })
        .style(if style.italic {
            Style::Italic
        } else {
            Style::Normal
        })
        .underline(if style.underline {
            cosmic_text::UnderlineStyle::Single
        } else {
            cosmic_text::UnderlineStyle::None
        })
}

fn set_rich_text(
    buffer: &mut Buffer,
    spans: &[(String, RichStyle)],
    base: &Attrs<'_>,
    alignment: Option<Align>,
) {
    buffer.set_rich_text(
        spans
            .iter()
            .map(|(text, style)| (text.as_str(), styled_attrs(base, *style))),
        base,
        Shaping::Advanced,
        alignment,
    );
}

fn draw_text(
    pixmap: &mut Pixmap,
    e: &TextElement,
    dpi: f64,
    fonts: &mut FontSystem,
    swash: &mut SwashCache,
    ctx: &ResolveContext<'_>,
) -> Result<(), RenderError> {
    let Some(rect) = rect_for(&e.base, dpi) else {
        return Ok(());
    };
    if let Some(fill) = e.fill.as_deref().and_then(parse_color) {
        fill_rect(pixmap, rect, fill);
    }
    if let Some(stroke) = e.stroke.as_deref().and_then(parse_color) {
        stroke_rect(pixmap, rect, stroke, px(e.stroke_w, dpi));
    }

    let spans = parse_rich_html(&ctx.resolve(&e.html));
    if spans.iter().all(|(text, _)| text.trim().is_empty()) {
        return Ok(());
    }
    let pad = [
        px(e.pad[0], dpi),
        px(e.pad[1], dpi),
        px(e.pad[2], dpi),
        px(e.pad[3], dpi),
    ];
    let inner_w = (rect.width() - pad[1] - pad[3]).max(1.0);
    let inner_h = (rect.height() - pad[0] - pad[2]).max(1.0);
    let family = if e.font.trim().is_empty() {
        Family::SansSerif
    } else {
        Family::Name(&e.font)
    };
    let text_color = parse_color(&e.color).unwrap_or(tiny_skia::Color::BLACK);
    let tr = (text_color.red() * 255.0).round() as u8;
    let tg = (text_color.green() * 255.0).round() as u8;
    let tb = (text_color.blue() * 255.0).round() as u8;
    let ta = text_color.alpha();
    let attrs = Attrs::new()
        .family(family)
        .weight(if e.bold { Weight::BOLD } else { Weight::NORMAL })
        .style(if e.italic {
            Style::Italic
        } else {
            Style::Normal
        })
        .color(TextColor::rgba(tr, tg, tb, (ta * 255.0).round() as u8))
        .underline(if e.underline {
            cosmic_text::UnderlineStyle::Single
        } else {
            cosmic_text::UnderlineStyle::None
        });
    let alignment = match e.align.as_str() {
        "center" => Some(Align::Center),
        "right" => Some(Align::Right),
        _ => Some(Align::Left),
    };
    let mut font_size = (e.size * dpi / 72.0) as f32; // points -> pixels at the target dpi
    if e.fit {
        let mut candidate = font_size;
        for _ in 0..48 {
            let candidate_lh = if e.line_height > 0.0 {
                candidate * e.line_height as f32
            } else {
                candidate * 1.25
            };
            let mut measure = Buffer::new(fonts, Metrics::new(candidate, candidate_lh));
            measure.set_size(Some(inner_w), Some(inner_h));
            set_rich_text(&mut measure, &spans, &attrs, alignment);
            let (max_w, total_h) = {
                let mut buffer = measure.borrow_with(fonts);
                buffer
                    .layout_runs()
                    .fold((0.0f32, 0.0f32), |(max_w, max_h), run| {
                        (
                            max_w.max(run.line_w),
                            max_h.max(run.line_top + run.line_height),
                        )
                    })
            };
            if max_w <= inner_w && total_h <= inner_h {
                font_size = candidate;
                break;
            }
            if candidate <= 1.0 {
                font_size = 1.0;
                break;
            }
            candidate = (candidate * 0.92).max(1.0);
        }
    }
    let line_height = if e.line_height > 0.0 {
        font_size * e.line_height as f32
    } else {
        font_size * 1.25
    };
    let mut buffer = Buffer::new(fonts, Metrics::new(font_size, line_height));
    buffer.set_size(Some(inner_w), Some(inner_h));
    set_rich_text(&mut buffer, &spans, &attrs, alignment);
    let mut buffer = buffer.borrow_with(fonts);
    let total_h = buffer
        .layout_runs()
        .map(|run| run.line_top + run.line_height)
        .fold(0.0f32, f32::max);
    let y_off = match e.valign.as_str() {
        "middle" => ((inner_h - total_h) * 0.5).max(0.0),
        "bottom" => (inner_h - total_h).max(0.0),
        _ => 0.0,
    };
    let ox = rect.left() + pad[1];
    let oy = rect.top() + pad[0] + y_off;
    buffer.draw(
        swash,
        TextColor::rgba(tr, tg, tb, 255),
        |x, y, w, h, color| {
            let a = color.a() as f32 / 255.0 * ta;
            if a <= 0.0 {
                return;
            }
            for yy in y..(y + h as i32) {
                for xx in x..(x + w as i32) {
                    let gx = ox as i32 + xx;
                    let gy = oy as i32 + yy;
                    if gx >= 0
                        && gy >= 0
                        && (gx as u32) < pixmap.width()
                        && (gy as u32) < pixmap.height()
                    {
                        blend_pixel(pixmap, gx as u32, gy as u32, tr, tg, tb, a);
                    }
                }
            }
        },
    );
    Ok(())
}

fn blend_pixel(pixmap: &mut Pixmap, x: u32, y: u32, r: u8, g: u8, b: u8, alpha: f32) {
    let idx = (y as usize * pixmap.width() as usize + x as usize) * 4;
    let data = pixmap.data_mut();
    let a = alpha.clamp(0.0, 1.0);
    if a <= 0.0 {
        return;
    }
    let dst_a = data[idx + 3] as f32 / 255.0;
    let out_a = a + dst_a * (1.0 - a);
    if out_a <= 0.0 {
        return;
    }
    let blend = |src: u8, dst: u8| -> u8 {
        let src = src as f32 / 255.0;
        let dst = dst as f32 / 255.0;
        (((src * a + dst * dst_a * (1.0 - a)) / out_a) * 255.0)
            .round()
            .clamp(0.0, 255.0) as u8
    };
    data[idx] = blend(r, data[idx]);
    data[idx + 1] = blend(g, data[idx + 1]);
    data[idx + 2] = blend(b, data[idx + 2]);
    data[idx + 3] = (out_a * 255.0).round() as u8;
}

fn draw_shape(pixmap: &mut Pixmap, e: &ShapeElement, dpi: f64) -> Result<(), RenderError> {
    let Some(rect) = rect_for(&e.base, dpi) else {
        return Ok(());
    };
    let fill = e.fill.as_deref().and_then(parse_color);
    let stroke = e.stroke.as_deref().and_then(parse_color);
    let mut pb = PathBuilder::new();
    match e.shape.as_str() {
        "ellipse" => pb.push_oval(rect),
        "triangle" => {
            pb.move_to(rect.left() + rect.width() / 2.0, rect.top());
            pb.line_to(rect.right(), rect.bottom());
            pb.line_to(rect.left(), rect.bottom());
            pb.close();
        }
        "rtTriangle" => {
            pb.move_to(rect.left(), rect.top());
            pb.line_to(rect.right(), rect.bottom());
            pb.line_to(rect.left(), rect.bottom());
            pb.close();
        }
        "diamond" => {
            pb.move_to(rect.left() + rect.width() / 2.0, rect.top());
            pb.line_to(rect.right(), rect.top() + rect.height() / 2.0);
            pb.line_to(rect.left() + rect.width() / 2.0, rect.bottom());
            pb.line_to(rect.left(), rect.top() + rect.height() / 2.0);
            pb.close();
        }
        _ => pb.push_rect(rect),
    }
    if let Some(path) = pb.finish() {
        if let Some(color) = fill {
            let mut paint = Paint::default();
            paint.set_color(color);
            paint.anti_alias = true;
            pixmap.fill_path(
                &path,
                &paint,
                FillRule::Winding,
                Transform::identity(),
                None,
            );
        }
        if let Some(color) = stroke {
            let mut paint = Paint::default();
            paint.set_color(color);
            paint.anti_alias = true;
            let stroke = Stroke {
                width: px(e.stroke_w, dpi).max(0.05),
                ..Default::default()
            };
            pixmap.stroke_path(&path, &paint, &stroke, Transform::identity(), None);
        }
    }
    Ok(())
}

fn draw_line(pixmap: &mut Pixmap, e: &LineElement, dpi: f64) -> Result<(), RenderError> {
    let Some(color) = parse_color(&e.stroke) else {
        return Ok(());
    };
    let mut pb = PathBuilder::new();
    pb.move_to(px(e.x1, dpi), px(e.y1, dpi));
    pb.line_to(px(e.x2, dpi), px(e.y2, dpi));
    if let Some(path) = pb.finish() {
        let mut paint = Paint::default();
        paint.set_color(color);
        paint.anti_alias = true;
        let stroke = Stroke {
            width: px(e.stroke_w.max(0.1), dpi),
            ..Default::default()
        };
        pixmap.stroke_path(&path, &paint, &stroke, Transform::identity(), None);
    }
    Ok(())
}

fn draw_barcode(
    pixmap: &mut Pixmap,
    e: &BarcodeElement,
    dpi: f64,
    fonts: &mut FontSystem,
    swash: &mut SwashCache,
    ctx: &ResolveContext<'_>,
) -> Result<(), RenderError> {
    let Some(rect) = rect_for(&e.base, dpi) else {
        return Ok(());
    };
    let value = ctx.resolve(&e.value);
    let color = parse_color(&e.color).unwrap_or(tiny_skia::Color::BLACK);
    if let Some(symbol) = encode_special(&e.format, &value)? {
        match symbol {
            BarcodeSymbol::Linear(bits) => draw_linear(
                pixmap, rect, &bits, e, dpi, &value, color, fonts, swash, ctx,
            )?,
            BarcodeSymbol::Matrix(matrix) => draw_matrix(pixmap, rect, &matrix, color, 1),
            BarcodeSymbol::Hex(matrix) => draw_maxicode(pixmap, rect, &matrix, color),
        }
        return Ok(());
    }
    if e.format.eq_ignore_ascii_case("DATAMATRIX") {
        let matrix = encode_datamatrix(&value)?;
        draw_matrix(pixmap, rect, &matrix, color, 1);
        return Ok(());
    }
    if e.format.eq_ignore_ascii_case("GS1-DATAMATRIX")
        || e.format.eq_ignore_ascii_case("GS1DATAMATRIX")
    {
        let matrix = encode_gs1_datamatrix(&value)?;
        draw_matrix(pixmap, rect, &matrix, color, 1);
        return Ok(());
    }
    if e.format.eq_ignore_ascii_case("PDF417") || e.format.eq_ignore_ascii_case("AZTEC") {
        let matrix = encode_rxing(&e.format, &value)?;
        let quiet = if e.format.eq_ignore_ascii_case("AZTEC") {
            1
        } else {
            2
        };
        draw_matrix(pixmap, rect, &matrix, color, quiet);
        return Ok(());
    }
    let bits = encode_1d(&e.format, &value)?;
    if bits.is_empty() {
        return Ok(());
    }
    draw_linear(
        pixmap, rect, &bits, e, dpi, &value, color, fonts, swash, ctx,
    )
}

#[allow(clippy::too_many_arguments)]
fn draw_linear(
    pixmap: &mut Pixmap,
    rect: Rect,
    bits: &[u8],
    e: &BarcodeElement,
    dpi: f64,
    value: &str,
    color: tiny_skia::Color,
    fonts: &mut FontSystem,
    swash: &mut SwashCache,
    ctx: &ResolveContext<'_>,
) -> Result<(), RenderError> {
    let text_h = if e.show_text {
        (e.text_size * dpi / 72.0) as f32 + px(1.0, dpi)
    } else {
        0.0
    };
    let bars_h = (rect.height() - text_h).max(1.0);
    let module_w = rect.width() / bits.len() as f32;
    for (i, bit) in bits.iter().enumerate() {
        if *bit != 0 {
            let x = rect.left() + i as f32 * module_w;
            let bar =
                Rect::from_xywh(x, rect.top(), module_w.max(1.0 / dpi as f32), bars_h).unwrap();
            fill_rect(pixmap, bar, color);
        }
    }
    if e.show_text {
        let text_rect =
            Rect::from_xywh(rect.left(), rect.top() + bars_h, rect.width(), text_h).unwrap();
        let text = TextElement {
            base: label_core::ElementBase {
                id: e.base.id.clone(),
                x: (text_rect.left() / px(1.0, dpi)) as f64,
                y: (text_rect.top() / px(1.0, dpi)) as f64,
                w: (text_rect.width() / px(1.0, dpi)) as f64,
                h: (text_rect.height() / px(1.0, dpi)) as f64,
                ..Default::default()
            },
            html: value.to_string(),
            font: e.font.clone(),
            size: e.text_size,
            color: e.color.clone(),
            bold: false,
            italic: false,
            underline: false,
            align: "center".to_string(),
            dir: "auto".to_string(),
            valign: "middle".to_string(),
            line_height: 0.0,
            letter_spacing: 0.0,
            pad: [0.0, 0.0, 0.0, 0.0],
            wrap: false,
            fit: false,
            fill: None,
            stroke: None,
            stroke_w: 0.0,
            radius: 0.0,
        };
        draw_text(pixmap, &text, dpi, fonts, swash, ctx)?;
    }
    Ok(())
}

fn draw_maxicode(pixmap: &mut Pixmap, rect: Rect, matrix: &HexMatrix, color: tiny_skia::Color) {
    // One extra half-module of width accounts for the odd-row offset.
    let module_w = rect.width() / (matrix.cols as f32 + 0.5);
    let module_h = rect.height() / matrix.rows as f32;
    let module = module_w.min(module_h);
    let ox = rect.left() + (rect.width() - module * (matrix.cols as f32 + 0.5)) / 2.0;
    let oy = rect.top() + (rect.height() - module * matrix.rows as f32) / 2.0;
    for row in 0..matrix.rows {
        let row_offset = if row % 2 == 1 { module * 0.5 } else { 0.0 };
        for col in 0..matrix.cols {
            if matrix.is_on(row, col) {
                let cx = ox + row_offset + (col as f32 + 0.5) * module;
                let cy = oy + (row as f32 + 0.5) * module;
                let mut pb = PathBuilder::new();
                pb.push_circle(cx, cy, module * 0.55);
                if let Some(path) = pb.finish() {
                    let mut paint = Paint::default();
                    paint.set_color(color);
                    paint.anti_alias = true;
                    pixmap.fill_path(
                        &path,
                        &paint,
                        FillRule::Winding,
                        Transform::identity(),
                        None,
                    );
                }
            }
        }
    }
}

fn draw_qr(
    pixmap: &mut Pixmap,
    e: &QrElement,
    dpi: f64,
    ctx: &ResolveContext<'_>,
) -> Result<(), RenderError> {
    let Some(rect) = rect_for(&e.base, dpi) else {
        return Ok(());
    };
    let value = ctx.resolve(&e.value);
    let qr = encode_qr(&value, &e.ecc)?;
    let color = parse_color(&e.color).unwrap_or(tiny_skia::Color::BLACK);
    draw_matrix(pixmap, rect, &qr, color, 4);
    Ok(())
}

fn draw_matrix(
    pixmap: &mut Pixmap,
    rect: Rect,
    matrix: &QrMatrix,
    color: tiny_skia::Color,
    quiet: usize,
) {
    let total_w = matrix.width + quiet * 2;
    let total_h = matrix.height + quiet * 2;
    let module = (rect.width() / total_w as f32).min(rect.height() / total_h as f32);
    let ox = rect.left() + (rect.width() - module * total_w as f32) / 2.0;
    let oy = rect.top() + (rect.height() - module * total_h as f32) / 2.0;
    for y in 0..matrix.height {
        for x in 0..matrix.width {
            if matrix.is_dark(x, y)
                && let Some(r) = Rect::from_xywh(
                    ox + (x + quiet) as f32 * module,
                    oy + (y + quiet) as f32 * module,
                    module.max(1.0),
                    module.max(1.0),
                )
            {
                fill_rect(pixmap, r, color);
            }
        }
    }
}

fn draw_image(
    pixmap: &mut Pixmap,
    e: &ImageElement,
    dpi: f64,
    ctx: &ResolveContext<'_>,
) -> Result<(), RenderError> {
    let Some(rect) = rect_for(&e.base, dpi) else {
        return Ok(());
    };
    let src = ctx.resolve(&e.src);
    let bytes = if let Some(rest) = src.strip_prefix("data:") {
        let Some((_mime, data)) = rest.split_once(",") else {
            return Ok(());
        };
        base64::engine::general_purpose::STANDARD
            .decode(data)
            .map_err(|err| RenderError::Image(err.to_string()))?
    } else if src.is_empty() {
        return Ok(());
    } else {
        std::fs::read(&src)?
    };
    let img = image::load_from_memory(&bytes).map_err(|err| RenderError::Image(err.to_string()))?;
    let img = img.to_rgba8();
    let img = if let Some(crop) = e.crop {
        let (sw, sh) = img.dimensions();
        let x = (crop[0].clamp(0.0, 1.0) * sw as f64).round() as u32;
        let y = (crop[1].clamp(0.0, 1.0) * sh as f64).round() as u32;
        let w = (crop[2].clamp(0.0, 1.0) * sw as f64).round() as u32;
        let h = (crop[3].clamp(0.0, 1.0) * sh as f64).round() as u32;
        if w == 0 || h == 0 || x >= sw || y >= sh {
            return Ok(());
        }
        image::imageops::crop_imm(&img, x, y, w.min(sw - x), h.min(sh - y)).to_image()
    } else {
        img
    };
    let target_w = rect.width().max(1.0) as u32;
    let target_h = rect.height().max(1.0) as u32;
    let mode = e.fit.as_deref().unwrap_or("fill").to_ascii_lowercase();
    let (sw, sh) = img.dimensions();
    let scale = match mode.as_str() {
        "contain" => (target_w as f64 / sw as f64).min(target_h as f64 / sh as f64),
        "cover" => (target_w as f64 / sw as f64).max(target_h as f64 / sh as f64),
        _ => 1.0,
    };
    let (draw_w, draw_h) = if mode == "fill" {
        (target_w, target_h)
    } else {
        (
            (sw as f64 * scale).round().max(1.0) as u32,
            (sh as f64 * scale).round().max(1.0) as u32,
        )
    };
    let resized =
        image::imageops::resize(&img, draw_w, draw_h, image::imageops::FilterType::Lanczos3);
    let offset_x = (target_w as i32 - draw_w as i32) / 2;
    let offset_y = (target_h as i32 - draw_h as i32) / 2;
    let left = rect.left() as i32;
    let top = rect.top() as i32;
    let opacity = e.opacity.unwrap_or(1.0).clamp(0.0, 1.0) as f32;
    for y in 0..draw_h {
        for x in 0..draw_w {
            let p = resized.get_pixel(x, y);
            let px_x = left + offset_x + x as i32;
            let px_y = top + offset_y + y as i32;
            if px_x >= 0
                && px_y >= 0
                && (px_x as u32) < pixmap.width()
                && (px_y as u32) < pixmap.height()
            {
                blend_pixel(
                    pixmap,
                    px_x as u32,
                    px_y as u32,
                    p[0],
                    p[1],
                    p[2],
                    p[3] as f32 / 255.0 * opacity,
                );
            }
        }
    }
    Ok(())
}

fn draw_path(pixmap: &mut Pixmap, e: &PathElement, dpi: f64) -> Result<(), RenderError> {
    let Some(rect) = rect_for(&e.base, dpi) else {
        return Ok(());
    };
    let scale_x = if e.vw > 0.0 {
        rect.width() / e.vw as f32
    } else {
        1.0
    };
    let scale_y = if e.vh > 0.0 {
        rect.height() / e.vh as f32
    } else {
        1.0
    };
    let mut pb = PathBuilder::new();
    let mut first = true;
    for command in e.d.split([' ', ',']) {
        let command = command.trim();
        if command.is_empty() {
            continue;
        }
        if command == "M" || command == "L" {
            continue;
        }
        let Some((x, y)) = command.split_once(',') else {
            continue;
        };
        let Ok(x) = x.parse::<f32>() else { continue };
        let Ok(y) = y.parse::<f32>() else { continue };
        let x = rect.left() + x * scale_x;
        let y = rect.top() + y * scale_y;
        if first {
            pb.move_to(x, y);
            first = false;
        } else {
            pb.line_to(x, y);
        }
    }
    if let Some(path) = pb.finish() {
        if let Some(color) = e.fill.as_deref().and_then(parse_color) {
            let mut paint = Paint::default();
            paint.set_color(color);
            paint.anti_alias = true;
            pixmap.fill_path(
                &path,
                &paint,
                FillRule::Winding,
                Transform::identity(),
                None,
            );
        }
        if let Some(color) = e.stroke.as_deref().and_then(parse_color) {
            let mut paint = Paint::default();
            paint.set_color(color);
            paint.anti_alias = true;
            let stroke = Stroke {
                width: px(e.stroke_w.max(0.05), dpi),
                ..Default::default()
            };
            pixmap.stroke_path(&path, &paint, &stroke, Transform::identity(), None);
        }
    }
    Ok(())
}
