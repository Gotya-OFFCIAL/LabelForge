//! Reader for Seagull Scientific BarTender `.btw` files.
//!
//! A `.btw` file is a prefix describing the document followed by two
//! length-prefixed PNG previews (image and mask) and a zlib container that
//! holds the serialized object model. This crate extracts the container and
//! previews without needing BarTender; the serialized object model itself is
//! version-specific and intentionally left opaque.

use base64::Engine as _;
use flate2::Compression;
use flate2::read::ZlibDecoder;
use flate2::write::ZlibEncoder;
use image::GenericImageView as _;
use label_core::{
    BarcodeElement, Document, Element, ElementBase, ImageElement, Page, QrElement, TextElement,
};
use serde::{Deserialize, Serialize};
use std::io::{Read, Write};
use std::path::Path;
use thiserror::Error;

const MAGIC: &[u8] = b"\r\nBarTender Format File\r\n";
/// Real BarTender files spell the product name with a space.
const MAGIC_SPACED: &[u8] = b"\r\nBar Tender Format File\r\n";
const END_META: &[u8] = &[0xFF, 0xFE, 0xFF, 0x00];
const PNG_SIGNATURE: &[u8] = &[0x89, b'P', b'N', b'G', 0x0D, 0x0A, 0x1A, 0x0A];
const ZLIB_PREFIX: &[u8] = &[0x00, 0x01];
/// Fragment after every design-object name in the MFC object graph.
const NAME_GUID: [u8; 15] = [
    0x8B, 0xE6, 0x9C, 0xE2, 0x82, 0xD6, 0x2B, 0x46, 0x96, 0x35, 0x19, 0xDC, 0x91, 0xA0, 0x38,
];

#[derive(Debug, Error)]
pub enum BtwError {
    #[error("not a BarTender format file (missing magic header)")]
    NotBtw,
    #[error("BarTender header end marker not found")]
    MissingHeaderEnd,
    #[error("truncated .btw data at offset {0}")]
    Truncated(usize),
    #[error("preview image #{index} is not a PNG")]
    InvalidPng { index: usize },
    #[error("I/O error: {0}")]
    Io(String),
    #[error("zlib container is invalid: {0}")]
    Zlib(String),
    #[error("image error: {0}")]
    Image(String),
    #[error("invalid page size {0:?}; use WxH in millimetres")]
    InvalidPageSize(String),
    #[error("preview image has no pixels")]
    EmptyPreview,
    #[error("native BTW export: {0}")]
    Native(String),
}

/// Parsed `.btw` container.
#[derive(Debug, Clone)]
pub struct BtwFile {
    /// Header bytes from the file start up to the first blob length.
    pub prefix: Vec<u8>,
    /// Length-prefixed preview PNG (label appearance).
    pub preview_png: Vec<u8>,
    /// Length-prefixed mask PNG (printable-area mask).
    pub mask_png: Vec<u8>,
    /// Raw container bytes as stored in the file (before inflation).
    pub container_raw: Vec<u8>,
    /// Decompressed container bytes (serialized object model).
    pub container: Vec<u8>,
    pub container_zlib: bool,
}

/// Encoding of a string recovered from the serialized BTW container.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum BtwStringEncoding {
    Utf16Le,
    Ascii,
}

/// One printable string recovered from the BTW container.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct BtwString {
    pub offset: usize,
    pub encoding: BtwStringEncoding,
    pub text: String,
}

/// A named substring record (`ShareName`, `ScreenData`, embedded substring).
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct BtwNamedSubstring {
    pub offset: usize,
    pub marker: String,
    pub name: String,
    pub value: String,
}

/// One named object section recovered from the flattened object stream.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct BtwObject {
    /// Offset of the object name string.
    pub offset: usize,
    /// Offset of the common object header, when located.
    pub start: Option<usize>,
    pub name: String,
    pub kind: String,
    pub values: Vec<BtwString>,
    /// X/Y of the object reference point in millimetres.
    pub x_mm: Option<f64>,
    pub y_mm: Option<f64>,
    pub width_mm: Option<f64>,
    pub height_mm: Option<f64>,
    /// Clockwise rotation in degrees.
    pub rotation_deg: Option<f64>,
    /// BarTender reference point: TopLeft, TopCenter, ... (if parsed).
    pub reference_point: Option<String>,
}

/// Best-effort view of the serialized BarTender object model.
///
/// The container is a proprietary serialized document. This parser recovers
/// the printable UTF-16LE and ASCII strings, named-substring records, and
/// named object sections (`Text 1`, `Barcode 1`, ...), and the common object
/// header (X/Y in mils, rotation, reference point) where the object start can
/// be located. Width/height are not guessed for text.
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct BtwObjectModel {
    pub strings: Vec<BtwString>,
    pub named_substrings: Vec<BtwNamedSubstring>,
    pub objects: Vec<BtwObject>,
}

impl BtwObjectModel {
    /// Top-level design objects: the Text/Barcode sections under the label
    /// template, excluding nested property-block strings and data-entry form
    /// controls that share the same name patterns.
    pub fn top_level_objects(&self) -> Vec<&BtwObject> {
        let label_end = self
            .objects
            .iter()
            .find(|object| object.kind == "layer")
            .map(|object| object.offset)
            .unwrap_or(usize::MAX);
        let max_offset = self
            .objects
            .iter()
            .map(|object| object.offset)
            .max()
            .unwrap_or(0)
            + 1;
        let mut barcode_ranges = Vec::new();
        for (index, object) in self.objects.iter().enumerate() {
            let (Some(start), "barcode") = (object.start, object.kind.as_str()) else {
                continue;
            };
            let end = self.objects[index + 1..]
                .iter()
                .filter(|candidate| candidate.offset > object.offset)
                .filter_map(|candidate| candidate.start)
                .find(|candidate| *candidate > start)
                .unwrap_or(max_offset);
            barcode_ranges.push((start, end));
        }
        let mut seen_starts = Vec::new();
        let mut result = Vec::new();
        for object in &self.objects {
            let Some(start) = object.start else {
                continue;
            };
            if object.offset >= label_end
                || !matches!(object.kind.as_str(), "text" | "barcode")
                || seen_starts.contains(&start)
            {
                continue;
            }
            if object.kind == "text"
                && (text_is_boilerplate(object)
                    || barcode_ranges
                        .iter()
                        .any(|(from, to)| start >= *from && start < *to))
            {
                continue;
            }
            seen_starts.push(start);
            result.push(object);
        }
        result
    }

    pub fn utf16_count(&self) -> usize {
        self.strings
            .iter()
            .filter(|value| value.encoding == BtwStringEncoding::Utf16Le)
            .count()
    }

    pub fn ascii_count(&self) -> usize {
        self.strings
            .iter()
            .filter(|value| value.encoding == BtwStringEncoding::Ascii)
            .count()
    }

    pub fn parse(container: &[u8]) -> Self {
        let mut strings = utf16_strings(container);
        strings.extend(ascii_strings(container));
        strings.sort_by_key(|value| value.offset);
        let mut named_substrings = named_substrings(container, &strings);
        let mut objects = objects_from_strings(container, &strings);
        objects.extend(generic_objects(container));
        objects.sort_by_key(|object| object.offset);
        objects.dedup_by_key(|object| object.offset);
        let object_offsets: Vec<usize> = objects.iter().map(|object| object.offset).collect();
        for record in native_named_substring_records(container, &object_offsets) {
            let Some((value, _)) = record
                .value_spans
                .first()
                .and_then(|(start, _)| wstr_at(container, *start))
            else {
                continue;
            };
            if named_substrings
                .iter()
                .any(|existing| existing.name == record.name && existing.value == value)
            {
                continue;
            }
            named_substrings.push(BtwNamedSubstring {
                offset: record.value_spans[0].0,
                marker: "record".to_string(),
                name: record.name,
                value,
            });
        }
        Self {
            strings,
            named_substrings,
            objects,
        }
    }
}

impl BtwFile {
    /// Parse a `.btw` file from memory.
    pub fn parse(data: &[u8]) -> Result<Self, BtwError> {
        let magic = [MAGIC, MAGIC_SPACED]
            .into_iter()
            .find(|magic| data.starts_with(magic))
            .ok_or(BtwError::NotBtw)?;
        let prefix_end = match find_sequence(data, END_META, magic.len()) {
            Some(position) => skip_padding(data, position + END_META.len())?,
            None => {
                let preview = find_sequence(data, PNG_SIGNATURE, magic.len())
                    .ok_or(BtwError::MissingHeaderEnd)?;
                preview.checked_sub(4).ok_or(BtwError::MissingHeaderEnd)?
            }
        };
        let prefix = data[..prefix_end].to_vec();

        let (preview_png, after_preview) = read_png(data, prefix_end, 0)?;
        let mask_start = skip_padding(data, after_preview)?;
        let (mask_png, after_mask) = read_png(data, mask_start, 1)?;
        let container_start = skip_padding(data, after_mask)?;
        if container_start >= data.len() {
            return Err(BtwError::Truncated(container_start));
        }

        let (container_raw, container_zlib) = if data[container_start..].starts_with(ZLIB_PREFIX) {
            (data[container_start + ZLIB_PREFIX.len()..].to_vec(), true)
        } else {
            (data[container_start..].to_vec(), false)
        };
        let container = if container_zlib {
            let mut decoder = ZlibDecoder::new(container_raw.as_slice());
            let mut out = Vec::new();
            decoder
                .read_to_end(&mut out)
                .map_err(|err| BtwError::Zlib(err.to_string()))?;
            out
        } else {
            container_raw.clone()
        };

        Ok(Self {
            prefix,
            preview_png,
            mask_png,
            container_raw,
            container,
            container_zlib,
        })
    }

    pub fn open(path: impl AsRef<Path>) -> Result<Self, BtwError> {
        let data = std::fs::read(path).map_err(|err| BtwError::Io(err.to_string()))?;
        Self::parse(&data)
    }

    /// Decoded preview dimensions in pixels.
    pub fn preview_dimensions(&self) -> Result<(u32, u32), BtwError> {
        Ok(image::load_from_memory(&self.preview_png)
            .map_err(|err| BtwError::Image(err.to_string()))?
            .dimensions())
    }

    /// Physical page size from the PNG pHYs chunk, in millimetres.
    pub fn preview_physical_size(&self) -> Option<(f64, f64)> {
        let (width, height) = png_dimensions(&self.preview_png)?;
        let (x_ppm, y_ppm) = png_phys(&self.preview_png)?;
        Some((
            width as f64 * 1000.0 / x_ppm as f64,
            height as f64 * 1000.0 / y_ppm as f64,
        ))
    }

    /// Native page size from the serialized page-setup record.
    pub fn native_page_size(&self) -> Option<(f64, f64)> {
        let (width, height) = native_page_offsets(&self.container)?;
        Some((
            i32_at(&self.container, width)? as f64 * 0.0254,
            i32_at(&self.container, height)? as f64 * 0.0254,
        ))
    }

    /// Decode an embedded `BTWJSON/1` document model (written by
    /// `write_export`). Returns `None` for native BarTender object streams.
    pub fn embedded_document(&self) -> Option<Document> {
        let payload = self.container.strip_prefix(b"BTWJSON/1\n")?;
        serde_json::from_slice(payload).ok()
    }

    /// Prefer an embedded editable document; otherwise fall back to a flat
    /// preview image label.
    pub fn to_document_preferred(
        &self,
        name: &str,
        page_mm: Option<(f64, f64)>,
        fallback_dpi: f64,
    ) -> Result<Document, BtwError> {
        if let Some(document) = self.embedded_document() {
            return Ok(document);
        }
        self.to_document(name, page_mm, fallback_dpi)
    }

    /// Create a flat image label from the preview. The preview is embedded as
    /// a data URL, so the resulting `.lbl` is self-contained but not editable
    /// object-by-object.
    pub fn to_document(
        &self,
        name: &str,
        page_mm: Option<(f64, f64)>,
        fallback_dpi: f64,
    ) -> Result<Document, BtwError> {
        let (px_w, px_h) = self.preview_dimensions()?;
        if px_w == 0 || px_h == 0 {
            return Err(BtwError::EmptyPreview);
        }
        let (page_w, page_h) = match page_mm.or_else(|| self.preview_physical_size()) {
            Some(size) => size,
            None => (
                px_w as f64 * 25.4 / fallback_dpi,
                px_h as f64 * 25.4 / fallback_dpi,
            ),
        };
        let src = format!(
            "data:image/png;base64,{}",
            base64::engine::general_purpose::STANDARD.encode(&self.preview_png)
        );
        Ok(Document {
            name: name.to_string(),
            page: Page {
                w: page_w,
                h: page_h,
                bg: "#FFFFFF".to_string(),
                print_rotate: "auto".to_string(),
            },
            version: 1,
            elements: vec![Element::Image(ImageElement {
                base: ElementBase {
                    id: "btw-preview".to_string(),
                    x: 0.0,
                    y: 0.0,
                    w: page_w,
                    h: page_h,
                    ..Default::default()
                },
                src,
                fit: Some("contain".to_string()),
                crop: None,
                opacity: None,
            })],
            variables: Vec::new(),
            kind: "label".to_string(),
            uid: String::new(),
            saved: String::new(),
        })
    }

    /// Best-effort editable import of the native MFC object stream.
    ///
    /// Only top-level `Text` and `Barcode` objects with a located common
    /// header are converted. Values come from the same data-source records
    /// used by the native exporter; widths and heights fall back to compact
    /// defaults because BarTender stores them in per-class property blocks.
    pub fn to_document_objects(
        &self,
        name: &str,
        page_mm: Option<(f64, f64)>,
        fallback_dpi: f64,
    ) -> Result<Document, BtwError> {
        let (px_w, px_h) = self.preview_dimensions()?;
        if px_w == 0 || px_h == 0 {
            return Err(BtwError::EmptyPreview);
        }
        let (page_w, page_h) = page_mm
            .or_else(|| self.native_page_size())
            .or_else(|| self.preview_physical_size())
            .unwrap_or((
                px_w as f64 * 25.4 / fallback_dpi.max(1.0),
                px_h as f64 * 25.4 / fallback_dpi.max(1.0),
            ));
        let model = self.object_model();
        let object_offsets: Vec<usize> = model.objects.iter().map(|object| object.offset).collect();
        let named_substring_records =
            native_named_substring_records(&self.container, &object_offsets);
        let barcode_starts: Vec<usize> = model
            .objects
            .iter()
            .filter(|object| object.kind == "barcode")
            .filter_map(|object| object.start)
            .collect();
        let label_end = model
            .objects
            .iter()
            .find(|object| object.kind == "layer")
            .map(|object| object.offset)
            .unwrap_or(self.container.len());
        let mut barcode_ranges = Vec::new();
        for (index, object) in model.objects.iter().enumerate() {
            let (Some(start), "barcode") = (object.start, object.kind.as_str()) else {
                continue;
            };
            let end = model.objects[index + 1..]
                .iter()
                .filter(|candidate| candidate.offset > object.offset)
                .filter_map(|candidate| candidate.start)
                .find(|candidate| *candidate > start)
                .unwrap_or(self.container.len());
            barcode_ranges.push((start, end));
        }
        let mut elements = Vec::new();
        let mut seen_starts = Vec::new();
        for object in &model.objects {
            let Some(start) = object.start else {
                continue;
            };
            if seen_starts.contains(&start) {
                continue;
            }
            if object.offset >= label_end {
                continue;
            }
            if object.kind == "text"
                && (barcode_starts.contains(&start)
                    || barcode_ranges
                        .iter()
                        .any(|(from, to)| start >= *from && start < *to))
            {
                continue;
            }
            let (Some(x_mm), Some(y_mm)) = (object.x_mm, object.y_mm) else {
                continue;
            };
            let element = match object.kind.as_str() {
                "text" => {
                    if text_is_boilerplate(object) {
                        continue;
                    }
                    let Some(value) = native_text_value(&self.container, object) else {
                        continue;
                    };
                    if value.trim().is_empty() {
                        continue;
                    }
                    let width = object
                        .width_mm
                        .filter(|width| *width > 0.5)
                        .unwrap_or((page_w - x_mm).clamp(8.0, 60.0));
                    let height = 8.0;
                    let reference = object.reference_point.as_deref().unwrap_or("TopLeft");
                    let (dx, dy) = anchor_offset(reference, width, height);
                    Element::Text(TextElement {
                        base: ElementBase {
                            id: format!("btw-text-{}", elements.len() + 1),
                            x: x_mm + dx,
                            y: y_mm + dy,
                            w: width,
                            h: height,
                            rot: object.rotation_deg.unwrap_or(0.0),
                            ..Default::default()
                        },
                        html: value,
                        font: "Microsoft YaHei".to_string(),
                        size: 12.0,
                        color: "#000000".to_string(),
                        bold: false,
                        italic: false,
                        underline: false,
                        align: if reference.ends_with("Center") {
                            "center".to_string()
                        } else {
                            "left".to_string()
                        },
                        dir: "auto".to_string(),
                        valign: "top".to_string(),
                        line_height: 0.0,
                        letter_spacing: 0.0,
                        pad: [0.5, 0.5, 0.5, 0.5],
                        wrap: true,
                        fit: false,
                        fill: None,
                        stroke: None,
                        stroke_w: 0.0,
                        radius: 0.0,
                    })
                }
                "barcode" => {
                    let Some(value) =
                        native_barcode_value(&self.container, object, &named_substring_records)
                    else {
                        continue;
                    };
                    if value.trim().is_empty() {
                        continue;
                    }
                    let format = native_barcode_format(&self.container, start);
                    let width = object
                        .width_mm
                        .filter(|width| *width > 0.5)
                        .unwrap_or((page_w * 0.30).clamp(10.0, 60.0));
                    let height = object
                        .height_mm
                        .filter(|height| *height > 1.0)
                        .unwrap_or(15.0);
                    let (dx, dy) = anchor_offset(
                        object.reference_point.as_deref().unwrap_or("TopLeft"),
                        width,
                        height,
                    );
                    let base = ElementBase {
                        id: format!("btw-barcode-{}", elements.len() + 1),
                        x: x_mm + dx,
                        y: y_mm + dy,
                        w: width,
                        h: height,
                        rot: object.rotation_deg.unwrap_or(0.0),
                        ..Default::default()
                    };
                    if format == "QR" {
                        Element::Qr(QrElement {
                            base,
                            value,
                            ecc: "M".to_string(),
                            color: "#000000".to_string(),
                        })
                    } else {
                        Element::Barcode(BarcodeElement {
                            base,
                            format: format.to_string(),
                            value,
                            show_text: true,
                            text_size: 12.0,
                            font: "Microsoft YaHei".to_string(),
                            color: "#000000".to_string(),
                        })
                    }
                }
                _ => continue,
            };
            seen_starts.push(start);
            elements.push(element);
        }
        if elements.is_empty() {
            return Err(BtwError::Native(
                "no native text or barcode objects with a located header".to_string(),
            ));
        }
        elements.sort_by(|left, right| {
            let left = left.base();
            let right = right.base();
            left.y
                .partial_cmp(&right.y)
                .unwrap_or(std::cmp::Ordering::Equal)
                .then_with(|| {
                    left.x
                        .partial_cmp(&right.x)
                        .unwrap_or(std::cmp::Ordering::Equal)
                })
        });
        Ok(Document {
            name: name.to_string(),
            page: Page {
                w: page_w,
                h: page_h,
                bg: "#FFFFFF".to_string(),
                print_rotate: "auto".to_string(),
            },
            version: 1,
            elements,
            variables: Vec::new(),
            kind: "label".to_string(),
            uid: String::new(),
            saved: String::new(),
        })
    }

    /// A short human-readable description of the container header.
    pub fn header_hint(&self) -> Option<String> {
        let text: String = self
            .prefix
            .iter()
            .map(|&b| {
                if (0x20..0x7F).contains(&b) {
                    b as char
                } else {
                    '\n'
                }
            })
            .collect();
        text.lines()
            .map(str::trim)
            .find(|line| {
                line.len() > 8
                    && *line != "BarTender Format File"
                    && *line != "Bar Tender Format File"
            })
            .map(str::to_string)
    }

    /// Recover printable strings and named substrings from the container.
    pub fn object_model(&self) -> BtwObjectModel {
        BtwObjectModel::parse(&self.container)
    }

    /// Write a preview-backed BTW container.
    ///
    /// The file has the real BarTender container layout and can be read by
    /// this crate (and by `label btw import`). The object stream is a
    /// `BTWJSON/1` JSON document model rather than a native BarTender MFC
    /// archive; full native object-model export remains a separate step.
    pub fn write_export(
        path: impl AsRef<Path>,
        preview_png: &[u8],
        mask_png: &[u8],
        container: &[u8],
    ) -> Result<(), BtwError> {
        let mut out = Vec::new();
        out.extend_from_slice(MAGIC_SPACED);
        out.extend_from_slice(b"Application: LabelForge\r\n");
        out.extend_from_slice(b"Document: CompatibleVersion=11.2; ArchiveVersion=1\r\n");
        out.extend_from_slice(b"<Metadata><TemplateSize>preview</TemplateSize></Metadata>\r\n");
        out.extend_from_slice(END_META);
        out.extend_from_slice(&[0; 4]);
        out.extend_from_slice(&(preview_png.len() as u32).to_le_bytes());
        out.extend_from_slice(preview_png);
        out.extend_from_slice(&(mask_png.len() as u32).to_le_bytes());
        out.extend_from_slice(mask_png);
        out.extend_from_slice(ZLIB_PREFIX);
        let mut encoder = ZlibEncoder::new(Vec::new(), Compression::default());
        encoder
            .write_all(container)
            .map_err(|error| BtwError::Zlib(error.to_string()))?;
        let compressed = encoder
            .finish()
            .map_err(|error| BtwError::Zlib(error.to_string()))?;
        out.extend_from_slice(&compressed);
        std::fs::write(path, out).map_err(|error| BtwError::Io(error.to_string()))
    }
}

/// Embedded native template used by the text/Code128 native export subset.
/// The built-in template has one TextData and one BcC128Data slot.
pub fn native_template() -> &'static [u8] {
    include_bytes!("../assets/native-template.btw")
}

/// Embedded two-Text/two-barcode native template (Code128 + DataMatrix),
/// created by BarTender 2022 `Format.SaveAs` from a real design.
pub fn native_multi_template() -> &'static [u8] {
    include_bytes!("../assets/native-template-multi.btw")
}

fn rebuild_btw(template: &BtwFile, body: &[u8]) -> Result<Vec<u8>, BtwError> {
    rebuild_btw_with_previews(template, body, &template.preview_png, &template.mask_png)
}

fn rebuild_btw_with_previews(
    template: &BtwFile,
    body: &[u8],
    preview_png: &[u8],
    mask_png: &[u8],
) -> Result<Vec<u8>, BtwError> {
    let mut out = template.prefix.clone();
    out.extend_from_slice(&(preview_png.len() as u32).to_le_bytes());
    out.extend_from_slice(preview_png);
    out.extend_from_slice(&(mask_png.len() as u32).to_le_bytes());
    out.extend_from_slice(mask_png);
    out.extend_from_slice(ZLIB_PREFIX);
    let mut encoder = ZlibEncoder::new(Vec::new(), Compression::default());
    encoder
        .write_all(body)
        .map_err(|error| BtwError::Zlib(error.to_string()))?;
    out.extend_from_slice(
        &encoder
            .finish()
            .map_err(|error| BtwError::Zlib(error.to_string()))?,
    );
    Ok(out)
}

fn reclass_native_template(template: &[u8], from: &str, to: &str) -> Result<Vec<u8>, BtwError> {
    if from == to {
        return Ok(template.to_vec());
    }
    let parsed = BtwFile::parse(template)?;
    let mut needle = vec![0xFF, 0xFF, 1, 0];
    needle.extend_from_slice(&(from.len() as u16).to_le_bytes());
    needle.extend_from_slice(from.as_bytes());
    let position = find_sequence(&parsed.container, &needle, 0)
        .ok_or_else(|| BtwError::Native(format!("template class {from} was not found")))?;
    let mut replacement = vec![0xFF, 0xFF, 1, 0];
    replacement.extend_from_slice(&(to.len() as u16).to_le_bytes());
    replacement.extend_from_slice(to.as_bytes());
    let mut body = parsed.container.clone();
    body.splice(position..position + needle.len(), replacement);
    rebuild_btw(&parsed, &body)
}

fn barcode_class_for_format(format: &str) -> Option<&'static str> {
    Some(match format.trim().to_ascii_uppercase().as_str() {
        "CODE128" | "CODE-128" => "BcC128Data",
        "CODE39" | "CODE-39" => "BcC39Data",
        "EAN13" | "EAN-13" | "EAN" => "BcEan13Data",
        "EAN8" | "EAN-8" => "BcEan8Data",
        "UPCA" | "UPC-A" | "UPC" => "BcUpcAData",
        "ITF" | "ITF14" | "ITF-14" => "BcItf14Data",
        "CODABAR" => "BcCodabarData",
        _ => return None,
    })
}

/// Build the built-in native template for a single barcode family. The
/// template contains one TextData and one barcode slot; a document with a
/// different 1D family is exported by reclassing the Code128 prototype.
pub fn native_template_for_format(format: &str) -> Result<Vec<u8>, BtwError> {
    if format.trim().eq_ignore_ascii_case("DATAMATRIX") {
        return Ok(include_bytes!("../assets/native-template-datamatrix.btw").to_vec());
    }
    if matches!(
        format.trim().to_ascii_uppercase().as_str(),
        "CODE39" | "CODE-39"
    ) {
        return Ok(include_bytes!("../assets/native-template-code39.btw").to_vec());
    }
    if matches!(format.trim().to_ascii_uppercase().as_str(), "PDF417") {
        return Ok(include_bytes!("../assets/native-template-pdf417.btw").to_vec());
    }
    if matches!(format.trim().to_ascii_uppercase().as_str(), "MAXICODE") {
        return Ok(include_bytes!("../assets/native-template-maxicode.btw").to_vec());
    }
    if matches!(
        format.trim().to_ascii_uppercase().as_str(),
        "ITF" | "ITF14" | "ITF-14"
    ) {
        return Ok(include_bytes!("../assets/native-template-itf.btw").to_vec());
    }
    let class = barcode_class_for_format(format).ok_or_else(|| {
        BtwError::Native(format!(
            "no built-in native template for barcode format {format}; use --template"
        ))
    })?;
    reclass_native_template(native_template(), "BcC128Data", class)
}

/// Export a document as a native BarTender MFC object graph. One-Text/one-
/// barcode documents use the compact single-slot template; documents that
/// fit the built-in two-Text/two-barcode template use it automatically.
/// Larger layouts need [`write_native_document_with_template`] and a
/// caller-supplied template.
pub fn write_native_document(
    document: &Document,
    preview_png: &[u8],
    mask_png: &[u8],
) -> Result<Vec<u8>, BtwError> {
    let formats: Vec<String> = document
        .elements
        .iter()
        .filter_map(|element| match element {
            Element::Barcode(value) => Some(value.format.trim().to_ascii_uppercase()),
            _ => None,
        })
        .collect();
    let unique: Vec<&String> = formats.iter().fold(Vec::new(), |mut values, format| {
        if !values.contains(&format) {
            values.push(format);
        }
        values
    });
    let text_count = document
        .elements
        .iter()
        .filter(|element| matches!(element, Element::Text(_)))
        .count();
    let barcode_count = formats.len();
    let single = text_count <= 1 && barcode_count <= 1;
    if single && unique.len() > 1 {
        return Err(BtwError::Native(
            "built-in native export supports one barcode family per single-object document; use --template for mixed barcode families"
                .to_string(),
        ));
    }
    let template = if single {
        match unique.first() {
            Some(format) => native_template_for_format(format)?,
            None => native_template().to_vec(),
        }
    } else {
        native_multi_template().to_vec()
    };
    write_native_document_with_template_impl(
        &template,
        document,
        preview_png,
        mask_png,
        !single,
        true,
    )
}

/// Export using a caller-supplied native MFC template. Each Text/Barcode
/// element in the document is mapped to one template slot of the same type
/// and barcode format; document order is preserved.
pub fn write_native_document_with_template(
    template_bytes: &[u8],
    document: &Document,
    preview_png: &[u8],
    mask_png: &[u8],
) -> Result<Vec<u8>, BtwError> {
    write_native_document_with_template_impl(
        template_bytes,
        document,
        preview_png,
        mask_png,
        false,
        false,
    )
}

fn write_native_document_with_template_impl(
    template_bytes: &[u8],
    document: &Document,
    preview_png: &[u8],
    mask_png: &[u8],
    clear_unused_text: bool,
    clear_unused_barcodes: bool,
) -> Result<Vec<u8>, BtwError> {
    let template = BtwFile::parse(template_bytes)?;
    let model = template.object_model();
    let objects = model.top_level_objects();
    let text_objects: Vec<&BtwObject> = objects
        .iter()
        .copied()
        .filter(|object| object.kind == "text")
        .collect();
    let barcode_objects: Vec<&BtwObject> = objects
        .iter()
        .copied()
        .filter(|object| object.kind == "barcode")
        .collect();
    let texts: Vec<&TextElement> = document
        .elements
        .iter()
        .filter_map(|element| match element {
            Element::Text(value) => Some(value),
            _ => None,
        })
        .collect();
    let barcodes: Vec<&BarcodeElement> = document
        .elements
        .iter()
        .filter_map(|element| match element {
            Element::Barcode(value) => Some(value),
            _ => None,
        })
        .collect();
    if document.elements.len() != texts.len() + barcodes.len() {
        return Err(BtwError::Native(
            "native export currently supports Text and Barcode elements only".to_string(),
        ));
    }
    if texts.is_empty() && barcodes.is_empty() {
        return Err(BtwError::Native(
            "native export needs at least one text or barcode".to_string(),
        ));
    }
    if texts.len() > text_objects.len() || barcodes.len() > barcode_objects.len() {
        return Err(BtwError::Native(format!(
            "template has {} text / {} barcode slots; document needs {} / {}",
            text_objects.len(),
            barcode_objects.len(),
            texts.len(),
            barcodes.len()
        )));
    }
    let mut body = template.container.clone();
    let mut patches: Vec<(usize, usize, Vec<u8>)> = Vec::new();
    let object_offsets: Vec<usize> = model.objects.iter().map(|object| object.offset).collect();
    let named_substrings = native_named_substring_records(&body, &object_offsets);
    patch_native_page_size(&body, document, &mut patches)?;
    let mut text_used = vec![false; text_objects.len()];
    for text in &texts {
        let index = nearest_slot(&text_objects, &mut text_used, text.base.x, text.base.y)
            .ok_or_else(|| BtwError::Native("template text slot not found".to_string()))?;
        patch_native_text(
            &body,
            text_objects[index],
            text,
            &named_substrings,
            &mut patches,
        )?;
    }
    let mut barcode_used = vec![false; barcode_objects.len()];
    for barcode in &barcodes {
        let index = nearest_barcode_slot(
            &barcode_objects,
            &mut barcode_used,
            barcode.base.x,
            barcode.base.y,
            &barcode.format,
            &template.container,
        )
        .ok_or_else(|| {
            BtwError::Native(format!(
                "template has no free barcode slot for format {}",
                barcode.format
            ))
        })?;
        let slot = barcode_objects[index];
        let slot_format = native_barcode_format(&template.container, slot.start.unwrap_or(0));
        if !barcode_format_matches(slot_format, &barcode.format) {
            return Err(BtwError::Native(format!(
                "template barcode slot '{}' is {slot_format}; document needs {}; use a matching template",
                slot.name, barcode.format
            )));
        }
        patch_native_barcode(
            &body,
            barcode_objects[index],
            barcode,
            &named_substrings,
            &mut patches,
        )?;
    }
    if clear_unused_text {
        for (index, object) in text_objects.iter().enumerate() {
            if !text_used[index] {
                clear_unused_slot(
                    native_text_value_spans(&body, object, &named_substrings),
                    &mut patches,
                );
            }
        }
    }
    if clear_unused_barcodes {
        for (index, object) in barcode_objects.iter().enumerate() {
            if !barcode_used[index] {
                clear_unused_slot(
                    native_barcode_value_spans(&body, object, &named_substrings),
                    &mut patches,
                );
            }
        }
    }
    patches.sort_by_key(|patch| std::cmp::Reverse(patch.0));
    for (start, end, bytes) in patches {
        body.splice(start..end, bytes);
    }
    rebuild_btw_with_previews(&template, &body, preview_png, mask_png)
}

fn nearest_barcode_slot(
    objects: &[&BtwObject],
    used: &mut [bool],
    x: f64,
    y: f64,
    format: &str,
    container: &[u8],
) -> Option<usize> {
    let mut best: Option<(f64, usize)> = None;
    for (index, object) in objects.iter().enumerate() {
        if used[index] {
            continue;
        }
        let slot_format = native_barcode_format(container, object.start.unwrap_or(0));
        if !barcode_format_matches(slot_format, format) {
            continue;
        }
        let distance = match (object.x_mm, object.y_mm) {
            (Some(object_x), Some(object_y)) => (object_x - x).powi(2) + (object_y - y).powi(2),
            _ => f64::INFINITY,
        };
        if best.is_none_or(|(best_distance, _)| distance < best_distance) {
            best = Some((distance, index));
        }
    }
    if let Some((_distance, index)) = best {
        used[index] = true;
        Some(index)
    } else {
        None
    }
}

fn nearest_slot(objects: &[&BtwObject], used: &mut [bool], x: f64, y: f64) -> Option<usize> {
    let mut best: Option<(f64, usize)> = None;
    for (index, object) in objects.iter().enumerate() {
        if used[index] {
            continue;
        }
        let distance = match (object.x_mm, object.y_mm) {
            (Some(object_x), Some(object_y)) => (object_x - x).powi(2) + (object_y - y).powi(2),
            _ => f64::INFINITY,
        };
        if best.is_none_or(|(best_distance, _)| distance < best_distance) {
            best = Some((distance, index));
        }
    }
    if let Some((_distance, index)) = best {
        used[index] = true;
        Some(index)
    } else {
        None
    }
}

fn patch_native_page_size(
    body: &[u8],
    document: &Document,
    patches: &mut Vec<(usize, usize, Vec<u8>)>,
) -> Result<(), BtwError> {
    if let Some((width_offset, height_offset)) = native_page_offsets(body) {
        patches.push((
            width_offset,
            width_offset + 4,
            mm_to_mils(document.page.w).to_le_bytes().to_vec(),
        ));
        patches.push((
            height_offset,
            height_offset + 4,
            mm_to_mils(document.page.h).to_le_bytes().to_vec(),
        ));
    }
    Ok(())
}

fn native_page_offsets(body: &[u8]) -> Option<(usize, usize)> {
    for position in 0..body.len().saturating_sub(48) {
        if body[position..position + 6] != [0xFF, 0xFF, 0x00, 0x00, 0xFF, 0xFF]
            || body[position + 7..position + 10] != [1, 0, 0]
        {
            continue;
        }
        let width_offset = position + 10 + 28;
        let height_offset = position + 10 + 32;
        if i32_at(body, width_offset).is_some() && i32_at(body, height_offset).is_some() {
            return Some((width_offset, height_offset));
        }
    }
    None
}

fn native_text_value_spans(
    body: &[u8],
    object: &BtwObject,
    named_substrings: &[NativeNamedSubstring],
) -> Result<Vec<(usize, usize)>, BtwError> {
    if let Some(record) = named_substring_for_object(object, named_substrings) {
        return Ok(record.value_spans.clone());
    }
    let chosen = object.values.iter().rev().find_map(|candidate| {
        if candidate.encoding != BtwStringEncoding::Utf16Le {
            return None;
        }
        let text = candidate.text.as_str();
        if text.is_empty() || is_property_value(text) {
            return None;
        }
        let (parsed, _) = wstr_at(body, candidate.offset)?;
        (parsed == text).then_some(text.to_string())
    });
    if let Some(chosen) = chosen {
        let mut spans = Vec::new();
        for candidate in &object.values {
            if candidate.encoding == BtwStringEncoding::Utf16Le
                && candidate.text == chosen
                && let Some((parsed, end)) = wstr_at(body, candidate.offset)
                && parsed == chosen
            {
                spans.push((candidate.offset, end));
            }
        }
        if !spans.is_empty() {
            return Ok(spans);
        }
    }
    let start = object
        .start
        .ok_or_else(|| BtwError::Native("text object header missing".to_string()))?;
    runs(body, start.saturating_sub(1024), object.offset)
        .into_iter()
        .next_back()
        .map(|run| vec![(run.0, run.1)])
        .ok_or_else(|| BtwError::Native("template text value not found".to_string()))
}

fn patch_native_text(
    body: &[u8],
    object: &BtwObject,
    text: &TextElement,
    named_substrings: &[NativeNamedSubstring],
    patches: &mut Vec<(usize, usize, Vec<u8>)>,
) -> Result<(), BtwError> {
    let start = object
        .start
        .ok_or_else(|| BtwError::Native("text object header missing".to_string()))?;
    if text.html.contains('<') {
        return Err(BtwError::Native(
            "rich text cannot be exported to a native text object".to_string(),
        ));
    }
    let spans = native_text_value_spans(body, object, named_substrings)?;
    for (span_start, span_end) in &spans {
        patches.push((*span_start, *span_end, encode_wstr(&text.html)));
    }
    patch_native_position(body, start, text.base.x, text.base.y, patches)?;
    if text.wrap
        && let Some((_, run_end)) = spans.first()
        && body.get(run_end + 21) == Some(&1)
    {
        let width = mm_to_mils(text.base.w).to_le_bytes().to_vec();
        patches.push((run_end + 33, run_end + 37, width));
    }
    Ok(())
}

fn text_is_boilerplate(object: &BtwObject) -> bool {
    let has = |needle: &str| object.values.iter().any(|value| value.text == needle);
    !has("Screen Data")
        && !has("Data Source")
        && (has("999999") || has("1000000"))
        && has("Enter Data")
}

fn native_text_value(body: &[u8], object: &BtwObject) -> Option<String> {
    let start = object.start?;
    let values: Vec<&str> = object
        .values
        .iter()
        .map(|value| value.text.as_str())
        .collect();
    for (index, value) in values.iter().enumerate() {
        if value.is_empty() || is_property_value(value) {
            continue;
        }
        let colon = format!("{value}:");
        if values[index + 1..].contains(&colon.as_str()) {
            return Some((*value).to_string());
        }
    }
    runs(body, start.saturating_sub(1024), object.offset)
        .into_iter()
        .next()
        .map(|(_, _, value)| value)
        .or_else(|| {
            values
                .iter()
                .find(|value| {
                    !value.is_empty()
                        && !is_property_value(value)
                        && !value.chars().all(char::is_numeric)
                })
                .map(|value| (*value).to_string())
        })
}

fn native_barcode_value(
    body: &[u8],
    object: &BtwObject,
    records: &[NativeNamedSubstring],
) -> Option<String> {
    if let Some((value, _spans)) = resolve_barcode_value(body, object, records) {
        return Some(value);
    }
    native_barcode_run(body, object).map(|(_, _, value)| value)
}

/// The data source selected by a barcode object's record. `DataSource` is the
/// type marker that terminates the data-source block; the string right before
/// it is either a literal value or the name of a named data source/named
/// substring defined elsewhere in the container. Some BarTender builds write
/// the marker as `Data Source` and place the selected name after it instead.
fn barcode_record_value(object: &BtwObject) -> Option<String> {
    let values: Vec<&BtwString> = object
        .values
        .iter()
        .filter(|value| value.encoding == BtwStringEncoding::Utf16Le)
        .collect();
    let marker = values
        .iter()
        .rposition(|value| matches!(value.text.as_str(), "DataSource" | "Data Source"))?;
    let candidates: Vec<&BtwString> = if marker == 0 {
        values.iter().skip(1).copied().collect()
    } else {
        values[..marker].iter().rev().copied().collect()
    };
    candidates
        .into_iter()
        .map(|value| value.text.as_str())
        .find(|text| {
            !text.is_empty()
                && !is_property_value(text)
                && !barcode_placeholder(text)
                && !matches!(*text, "Screen Data" | "Data Source" | "Text")
        })
        .map(str::to_string)
}

/// Resolve a named data source's literal value pair: the record starts with
/// `[name][0x03 0x80][name]`, ends before the next such record, and stores its
/// value as the last `[value][0x01][value]` pair inside the block.
fn literal_table_value_spans(body: &[u8], name: &str) -> Option<Vec<(usize, usize)>> {
    let mut position = 0;
    let mut record_end = None;
    while let Some(marker) = find_sequence(body, UTF16_STRING_MARKER, position) {
        if let Some((text, first_end)) = wstr_at(body, marker)
            && text == name
            && body.get(first_end) == Some(&0x03)
            && body.get(first_end + 1) == Some(&0x80)
            && let Some((second, second_end)) = wstr_at(body, first_end + 2)
            && second == name
        {
            record_end = Some(second_end);
            break;
        }
        position = marker + 1;
    }
    let record_end = record_end?;
    let mut block_end = body.len();
    let mut position = record_end;
    while let Some(marker) = find_sequence(body, UTF16_STRING_MARKER, position) {
        if let Some((text, first_end)) = wstr_at(body, marker)
            && !text.is_empty()
            && body.get(first_end) == Some(&0x03)
            && body.get(first_end + 1) == Some(&0x80)
            && let Some((second, _)) = wstr_at(body, first_end + 2)
            && second == text
        {
            block_end = marker;
            break;
        }
        position = marker + 1;
    }
    let mut best: Option<(usize, usize, usize)> = None;
    let mut position = record_end;
    while position + 3 <= block_end {
        if body[position..position + 3] == *UTF16_STRING_MARKER
            && let Some((text, end)) = wstr_at(body, position)
            && !text.is_empty()
            && meaningful_text(&text)
            && !is_property_value(&text)
            && body.get(end) == Some(&0x01)
            && let Some((again, second_end)) = wstr_at(body, end + 1)
            && again == text
        {
            best = Some((position, end, second_end));
            position = second_end;
            continue;
        }
        position += 1;
    }
    best.map(|(first, first_end, second_end)| vec![(first, first_end), (first_end + 1, second_end)])
}

/// Resolve a barcode slot's current value and every container span that must
/// be rewritten: named substring record, named data source table entry, or a
/// literal stored in the object record itself.
fn resolve_barcode_value(
    body: &[u8],
    object: &BtwObject,
    records: &[NativeNamedSubstring],
) -> Option<(String, Vec<(usize, usize)>)> {
    let selected = barcode_record_value(object)?;
    if let Some(record) = records
        .iter()
        .find(|record| record.name == selected && !record.value_spans.is_empty())
        && let Some((value, _)) = wstr_at(body, record.value_spans[0].0)
    {
        return Some((value, record.value_spans.clone()));
    }
    if let Some(spans) = literal_table_value_spans(body, &selected)
        && let Some((value, _)) = wstr_at(body, spans[0].0)
    {
        return Some((value, spans));
    }
    let mut spans = Vec::new();
    for value in &object.values {
        if value.encoding == BtwStringEncoding::Utf16Le
            && value.text == selected
            && let Some((parsed, end)) = wstr_at(body, value.offset)
            && parsed == selected
        {
            spans.push((value.offset, end));
        }
    }
    if spans.is_empty() {
        return None;
    }
    Some((selected, spans))
}

fn native_barcode_run(body: &[u8], object: &BtwObject) -> Option<(usize, usize, String)> {
    let start = object.start?;
    let values = runs(body, start.saturating_sub(12288), object.offset);
    let preferred = object.values.iter().rev().find_map(|candidate| {
        let text = candidate.text.as_str();
        if text.is_empty()
            || matches!(
                text,
                "DataSource" | "Screen Data" | "NDS_Two" | "Field 1" | "Bar Code Data"
            )
            || text.chars().all(|character| character.is_ascii_digit())
        {
            return None;
        }
        values.iter().find(|(_, _, value)| value == text).cloned()
    });
    preferred
        .or_else(|| {
            values
                .iter()
                .rev()
                .find(|(_, _, value)| {
                    !value.is_empty()
                        && value != "Sample Text"
                        && !is_property_value(value)
                        && !value.chars().all(char::is_numeric)
                })
                .cloned()
        })
        .or_else(|| {
            values
                .iter()
                .rev()
                .find(|(_, _, value)| {
                    !value.is_empty() && value != "Sample Text" && !is_property_value(value)
                })
                .cloned()
        })
        .or_else(|| values.first().cloned())
}

fn native_barcode_format(container: &[u8], start: usize) -> &'static str {
    const CLASSES: &[(&[u8], &str)] = &[
        (b"BcC128", "CODE128"),
        (b"BcGS1", "GS1-128"),
        (b"BcC39", "CODE39"),
        (b"BcC93", "CODE93"),
        (b"BcC11", "CODE11"),
        (b"BcCodabar", "CODABAR"),
        (b"BcEAN13", "EAN13"),
        (b"BcEAN8", "EAN8"),
        (b"BcUPCA", "UPC-A"),
        (b"BcITF", "ITF"),
        (b"BcDataMatrix", "DATAMATRIX"),
        (b"BcDatamatrix", "DATAMATRIX"),
        (b"BcPDF417", "PDF417"),
        (b"BcPdf417", "PDF417"),
        (b"BcMaxiCode", "MAXICODE"),
        (b"BcMaxicode", "MAXICODE"),
        (b"BcQRCode", "QR"),
        (b"BcQrcode", "QR"),
        (b"BcAztec", "AZTEC"),
    ];
    let from = start.saturating_sub(2048);
    let to = (start + 2048).min(container.len());
    let mut best: Option<(usize, bool, &'static str)> = None;
    for (needle, format) in CLASSES {
        let mut position = from;
        while let Some(found) = find_sequence(&container[..to], needle, position) {
            let distance = found.abs_diff(start);
            if best.as_ref().is_none_or(|(best_distance, best_after, _)| {
                distance < *best_distance
                    || (distance == *best_distance && found <= start && *best_after)
            }) {
                best = Some((distance, found > start, *format));
            }
            position = found + needle.len();
        }
    }
    best.map(|(_, _, format)| format).unwrap_or("CODE128")
}

struct NativeNamedSubstring {
    name: String,
    value_spans: Vec<(usize, usize)>,
}

fn native_named_substring_records(
    body: &[u8],
    object_offsets: &[usize],
) -> Vec<NativeNamedSubstring> {
    let mut starts: Vec<(usize, String, usize)> = Vec::new();
    let mut from = 0;
    while let Some(name_start) = find_sequence(body, &[0xFF, 0xFE, 0xFF], from) {
        if let Some((name, name_end)) = wstr_at(body, name_start)
            && !name.is_empty()
            && name.len() <= 256
            && body.get(name_end + 1) == Some(&0x80)
            && let Some((second, second_end)) = wstr_at(body, name_end + 2)
            && second == name
        {
            starts.push((name_start, name, second_end));
        }
        from = name_start + 1;
    }
    starts.sort_by_key(|(start, _, _)| *start);
    starts.dedup_by_key(|(start, _, _)| *start);
    let mut out = Vec::with_capacity(starts.len());
    for (index, (name_start, name, second_end)) in starts.iter().enumerate() {
        let end = starts
            .get(index + 1)
            .map(|(next_start, _, _)| *next_start)
            .or_else(|| {
                object_offsets
                    .iter()
                    .copied()
                    .filter(|offset| *offset > *name_start)
                    .min()
            })
            .unwrap_or(body.len());
        if end <= *second_end {
            continue;
        }
        let mut spans = Vec::new();
        let mut position = *second_end;
        while position + 3 <= end {
            if body[position..position + 3] == [0xFF, 0xFE, 0xFF]
                && let Some((text, string_end)) = wstr_at(body, position)
                && string_end <= end
                && !text.is_empty()
                && meaningful_text(&text)
            {
                spans.push((position, string_end, text));
                position = string_end;
                continue;
            }
            position += 1;
        }
        let Some((_, _, value)) = spans.last() else {
            continue;
        };
        let value = value.clone();
        let value_spans = spans
            .into_iter()
            .filter(|(_, _, text)| *text == value)
            .map(|(start, end, _)| (start, end))
            .collect::<Vec<_>>();
        out.push(NativeNamedSubstring {
            name: name.clone(),
            value_spans,
        });
    }
    out
}

fn named_substring_for_object<'a>(
    object: &BtwObject,
    records: &'a [NativeNamedSubstring],
) -> Option<&'a NativeNamedSubstring> {
    let value = object.values.iter().rev().find(|value| {
        value.encoding == BtwStringEncoding::Utf16Le
            && !value.text.is_empty()
            && !is_property_value(&value.text)
    })?;
    records
        .iter()
        .find(|record| record.name == value.text && !record.value_spans.is_empty())
}

fn anchor_offset(reference_point: &str, width: f64, height: f64) -> (f64, f64) {
    match reference_point {
        "TopCenter" => (-width / 2.0, 0.0),
        "TopRight" => (-width, 0.0),
        "CenterLeft" => (0.0, -height / 2.0),
        "Center" => (-width / 2.0, -height / 2.0),
        "CenterRight" => (-width, -height / 2.0),
        "BottomLeft" => (0.0, -height),
        "BottomCenter" => (-width / 2.0, -height),
        "BottomRight" => (-width, -height),
        _ => (0.0, 0.0),
    }
}

fn native_barcode_value_spans(
    body: &[u8],
    object: &BtwObject,
    named_substrings: &[NativeNamedSubstring],
) -> Result<Vec<(usize, usize)>, BtwError> {
    if let Some((_value, spans)) = resolve_barcode_value(body, object, named_substrings) {
        return Ok(spans);
    }
    if let Some(record) = named_substring_for_object(object, named_substrings) {
        return Ok(record.value_spans.clone());
    }
    let chosen = object
        .values
        .iter()
        .rev()
        .find_map(|candidate| {
            if candidate.encoding != BtwStringEncoding::Utf16Le {
                return None;
            }
            let text = candidate.text.as_str();
            if text.is_empty() || is_property_value(text) || barcode_placeholder(text) {
                return None;
            }
            let (parsed, end) = wstr_at(body, candidate.offset)?;
            (parsed == text).then_some((text.to_string(), end))
        })
        .ok_or_else(|| BtwError::Native("template barcode value not found".to_string()))?;
    let mut spans = Vec::new();
    for candidate in &object.values {
        if candidate.encoding == BtwStringEncoding::Utf16Le
            && candidate.text == chosen.0
            && let Some((parsed, end)) = wstr_at(body, candidate.offset)
            && parsed == chosen.0
        {
            spans.push((candidate.offset, end));
        }
    }
    if spans.is_empty() {
        return Err(BtwError::Native(
            "template barcode value not found".to_string(),
        ));
    }
    Ok(spans)
}

fn patch_native_barcode(
    body: &[u8],
    object: &BtwObject,
    barcode: &BarcodeElement,
    named_substrings: &[NativeNamedSubstring],
    patches: &mut Vec<(usize, usize, Vec<u8>)>,
) -> Result<(), BtwError> {
    let start = object
        .start
        .ok_or_else(|| BtwError::Native("barcode object header missing".to_string()))?;
    let spans = native_barcode_value_spans(body, object, named_substrings)?;
    for (span_start, span_end) in &spans {
        patches.push((*span_start, *span_end, encode_wstr(&barcode.value)));
    }
    patch_native_position(body, start, barcode.base.x, barcode.base.y, patches)
}

fn clear_unused_slot(
    spans: Result<Vec<(usize, usize)>, BtwError>,
    patches: &mut Vec<(usize, usize, Vec<u8>)>,
) {
    if let Ok(spans) = spans {
        for (start, end) in spans {
            patches.push((start, end, encode_wstr("")));
        }
    }
}

fn barcode_format_matches(template: &str, requested: &str) -> bool {
    let normalize = |value: &str| value.trim().to_ascii_uppercase().replace(['-', '_'], "");
    normalize(template) == normalize(requested)
}

fn barcode_placeholder(value: &str) -> bool {
    matches!(
        value,
        "DataSource"
            | "Screen Data"
            | "NDS_Two"
            | "Field 1"
            | "Bar Code Data"
            | "Sample Text"
            | "Sample Prompt"
            | "Enter Data"
    ) || (value.starts_with("Bc") && value.ends_with("Data"))
}

fn patch_native_position(
    body: &[u8],
    start: usize,
    x: f64,
    y: f64,
    patches: &mut Vec<(usize, usize, Vec<u8>)>,
) -> Result<(), BtwError> {
    let mut xy = mm_to_mils(x).to_le_bytes().to_vec();
    xy.extend_from_slice(&mm_to_mils(y).to_le_bytes());
    patches.push((start, start + 8, xy));
    if let Some((_, path_end)) = wstr_at(body, start + 20) {
        patches.push((path_end + 19, path_end + 20, vec![0]));
    }
    Ok(())
}

fn mm_to_mils(value: f64) -> i32 {
    (value / 0.0254).round() as i32
}

fn encode_wstr(value: &str) -> Vec<u8> {
    let units: Vec<u16> = value.encode_utf16().collect();
    let mut out = vec![0xFF, 0xFE, 0xFF];
    if units.len() < 0xFF {
        out.push(units.len() as u8);
    } else if units.len() < 0xFFFE {
        out.push(0xFF);
        out.extend_from_slice(&(units.len() as u16).to_le_bytes());
    } else {
        out.extend_from_slice(&[0xFF, 0xFF, 0xFF]);
        out.extend_from_slice(&(units.len() as u32).to_le_bytes());
    }
    for unit in units {
        out.extend_from_slice(&unit.to_le_bytes());
    }
    out
}

/// Parse a `WxH` or `W,H` millimetre page size.
pub fn parse_page_size(value: &str) -> Result<(f64, f64), BtwError> {
    let normalized = value.replace(',', "x");
    let (w, h) = normalized
        .split_once('x')
        .ok_or_else(|| BtwError::InvalidPageSize(value.to_string()))?;
    let w: f64 = w
        .trim()
        .parse()
        .map_err(|_| BtwError::InvalidPageSize(value.to_string()))?;
    let h: f64 = h
        .trim()
        .parse()
        .map_err(|_| BtwError::InvalidPageSize(value.to_string()))?;
    if w <= 0.0 || h <= 0.0 {
        return Err(BtwError::InvalidPageSize(value.to_string()));
    }
    Ok((w, h))
}

fn find_sequence(data: &[u8], needle: &[u8], from: usize) -> Option<usize> {
    if needle.is_empty() || from >= data.len() {
        return None;
    }
    data[from..]
        .windows(needle.len())
        .position(|window| window == needle)
        .map(|pos| pos + from)
}

fn skip_padding(data: &[u8], mut offset: usize) -> Result<usize, BtwError> {
    while offset + 4 <= data.len() {
        if data[offset..offset + 4].iter().any(|&byte| byte != 0) {
            return Ok(offset);
        }
        offset += 4;
    }
    Err(BtwError::Truncated(offset))
}

fn read_u32(data: &[u8], offset: usize) -> Result<u32, BtwError> {
    let bytes = data
        .get(offset..offset + 4)
        .ok_or(BtwError::Truncated(offset))?;
    Ok(u32::from_le_bytes(bytes.try_into().unwrap()))
}

fn read_png(data: &[u8], offset: usize, index: usize) -> Result<(Vec<u8>, usize), BtwError> {
    let length = read_u32(data, offset)? as usize;
    let start = offset + 4;
    let end = start
        .checked_add(length)
        .ok_or(BtwError::Truncated(start))?;
    let png = data.get(start..end).ok_or(BtwError::Truncated(start))?;
    if !png.starts_with(PNG_SIGNATURE) {
        return Err(BtwError::InvalidPng { index });
    }
    Ok((png.to_vec(), end))
}

const UTF16_STRING_MARKER: &[u8] = &[0xFF, 0xFE, 0xFF];
const MAX_UTF16_UNITS: usize = 4096;

fn utf16_strings(container: &[u8]) -> Vec<BtwString> {
    let mut out = Vec::new();
    let mut offset = 0;
    while offset + 4 <= container.len() {
        if container[offset..offset + 3] == *UTF16_STRING_MARKER {
            let (length, text_start) = if container[offset + 3] == 0xFF {
                if offset + 6 > container.len() {
                    offset += 1;
                    continue;
                }
                (
                    u16::from_le_bytes([container[offset + 4], container[offset + 5]]) as usize,
                    offset + 6,
                )
            } else {
                (container[offset + 3] as usize, offset + 4)
            };
            if length > 0 && length <= MAX_UTF16_UNITS && text_start + length * 2 <= container.len()
            {
                let end = text_start + length * 2;
                let units: Vec<u16> = container[text_start..end]
                    .as_chunks::<2>()
                    .0
                    .iter()
                    .map(|pair| u16::from_le_bytes(*pair))
                    .collect();
                if let Ok(text) = String::from_utf16(&units)
                    && meaningful_text(&text)
                {
                    out.push(BtwString {
                        offset,
                        encoding: BtwStringEncoding::Utf16Le,
                        text,
                    });
                    offset = end;
                    continue;
                }
            }
        }
        offset += 1;
    }
    out
}

fn ascii_strings(container: &[u8]) -> Vec<BtwString> {
    let mut out = Vec::new();
    let mut start = None;
    for (index, &byte) in container.iter().enumerate() {
        if (0x20..=0x7E).contains(&byte) {
            start.get_or_insert(index);
        } else if let Some(from) = start.take()
            && index - from >= 4
        {
            let text = String::from_utf8_lossy(&container[from..index]).to_string();
            if meaningful_text(&text) {
                out.push(BtwString {
                    offset: from,
                    encoding: BtwStringEncoding::Ascii,
                    text,
                });
            }
        }
    }
    if let Some(from) = start
        && container.len() - from >= 4
    {
        let text = String::from_utf8_lossy(&container[from..]).to_string();
        if meaningful_text(&text) {
            out.push(BtwString {
                offset: from,
                encoding: BtwStringEncoding::Ascii,
                text,
            });
        }
    }
    out
}

fn named_substrings(container: &[u8], strings: &[BtwString]) -> Vec<BtwNamedSubstring> {
    const MARKERS: [(&[u8], &str); 4] = [
        (b"S\0h\0a\0r\0e\0 \0N\0a\0m\0e\0", "ShareName"),
        (b"S\0h\0a\0r\0e\0N\0a\0m\0e\0", "ShareName"),
        (b"S\0c\0r\0e\0e\0n\0 \0D\0a\0t\0a\0", "ScreenData"),
        (&[0xFF, 0xFF, 0x03, 0x80], "embedded"),
    ];
    let mut out = Vec::new();
    for (marker, label) in MARKERS {
        let mut from = 0;
        while let Some(position) = find_sequence(container, marker, from) {
            let marker_end = position + marker.len();
            let following: Vec<&BtwString> = strings
                .iter()
                .filter(|value| {
                    value.offset >= marker_end && value.encoding == BtwStringEncoding::Utf16Le
                })
                .take(23)
                .collect();
            if following.len() == 23 {
                let name = following[0].text.clone();
                let value = following[22].text.clone();
                if !name.is_empty() && !value.is_empty() && !is_property_value(&value) {
                    out.push(BtwNamedSubstring {
                        offset: position,
                        marker: label.to_string(),
                        name,
                        value,
                    });
                }
            }
            from = marker_end;
        }
    }
    out.sort_by_key(|value| value.offset);
    out.dedup_by(|left, right| {
        left.marker == right.marker && left.name == right.name && left.value == right.value
    });
    out
}

fn is_property_value(value: &str) -> bool {
    matches!(
        value,
        "Box Options"
            | "BackgroundPicturePage"
            | "PredefinedStocksPage"
            | "PromptOptionsPage"
            | "DataSource"
            | "Screen Data"
            | "Use Printer Settings"
    ) || value.ends_with("Page")
}

fn objects_from_strings(container: &[u8], strings: &[BtwString]) -> Vec<BtwObject> {
    let mut out = Vec::new();
    let mut current: Option<(usize, String, &'static str, usize)> = None;
    let mut push = |start: usize, end: usize, name: String, kind: &'static str, offset: usize| {
        let geometry = object_geometry(container, offset);
        let dimensions = geometry
            .as_ref()
            .and_then(|value| object_dimensions(container, value.start, offset, kind));
        out.push(BtwObject {
            offset,
            start: geometry.as_ref().map(|value| value.start),
            name,
            kind: kind.to_string(),
            values: strings[start..end].to_vec(),
            x_mm: geometry.as_ref().map(|value| value.x_mm),
            y_mm: geometry.as_ref().map(|value| value.y_mm),
            width_mm: dimensions.as_ref().and_then(|value| value.0),
            height_mm: dimensions.as_ref().and_then(|value| value.1),
            rotation_deg: geometry.as_ref().map(|value| value.rotation_deg),
            reference_point: geometry.map(|value| value.reference_point),
        });
    };
    for (index, value) in strings.iter().enumerate() {
        if let Some(kind) = object_kind(&value.text) {
            if let Some((start, name, kind, offset)) = current.take() {
                push(start, index, name, kind, offset);
            }
            current = Some((index + 1, value.text.clone(), kind, value.offset));
        }
    }
    if let Some((start, name, kind, offset)) = current {
        push(start, strings.len(), name, kind, offset);
    }
    out
}

fn generic_objects(container: &[u8]) -> Vec<BtwObject> {
    let mut out = Vec::new();
    let mut from = 0;
    while let Some(guid) = find_sequence(container, &NAME_GUID, from) {
        let name = (guid.saturating_sub(512)..guid).find_map(|start| {
            let (name, end) = wstr_at(container, start)?;
            (end == guid && meaningful_text(&name)).then_some((start, name))
        });
        if let Some((name_offset, name)) = name
            && object_kind(&name).is_none()
        {
            let geometry = object_geometry(container, name_offset);
            out.push(BtwObject {
                offset: name_offset,
                start: geometry.as_ref().map(|value| value.start),
                name,
                kind: "object".to_string(),
                values: Vec::new(),
                x_mm: geometry.as_ref().map(|value| value.x_mm),
                y_mm: geometry.as_ref().map(|value| value.y_mm),
                width_mm: None,
                height_mm: None,
                rotation_deg: geometry.as_ref().map(|value| value.rotation_deg),
                reference_point: geometry.map(|value| value.reference_point),
            });
        }
        from = guid + NAME_GUID.len();
    }
    out
}

fn i32_at(data: &[u8], offset: usize) -> Option<i32> {
    let bytes = data.get(offset..offset + 4)?;
    Some(i32::from_le_bytes(bytes.try_into().ok()?))
}

fn wstr_at(data: &[u8], offset: usize) -> Option<(String, usize)> {
    if data.get(offset..offset + 3)? != [0xFF, 0xFE, 0xFF] {
        return None;
    }
    let mut position = offset + 3;
    let mut length = *data.get(position)? as usize;
    position += 1;
    if length == 0xFF {
        length = u16::from_le_bytes(data.get(position..position + 2)?.try_into().ok()?) as usize;
        position += 2;
        if length == 0xFFFF {
            length =
                u32::from_le_bytes(data.get(position..position + 4)?.try_into().ok()?) as usize;
            position += 4;
        }
    }
    if length > MAX_UTF16_UNITS {
        return None;
    }
    let end = position.checked_add(length.checked_mul(2)?)?;
    let raw = data.get(position..end)?;
    let units: Vec<u16> = raw
        .as_chunks::<2>()
        .0
        .iter()
        .map(|pair| u16::from_le_bytes(*pair))
        .collect();
    let text = String::from_utf16(&units).ok()?;
    Some((text, end))
}

fn runs(container: &[u8], from: usize, to: usize) -> Vec<(usize, usize, String)> {
    let mask: Vec<u8> = "(???) ???-????"
        .encode_utf16()
        .flat_map(|unit| unit.to_le_bytes())
        .collect();
    let mut out = Vec::new();
    let mut position = from;
    while let Some(mask_start) = find_sequence(container, &mask, position) {
        if mask_start >= to {
            break;
        }
        let Some((_, after_mask)) = wstr_at(container, mask_start.saturating_sub(4))
            .or_else(|| wstr_at(container, mask_start.saturating_sub(6)))
        else {
            position = mask_start + mask.len();
            continue;
        };
        let value_start =
            after_mask + wstr_at(container, after_mask).map_or(0, |(_, end)| end - after_mask) + 4;
        if let Some((value, end)) = wstr_at(container, value_start) {
            out.push((value_start, end, value));
            position = end;
        } else {
            position = mask_start + mask.len();
        }
    }
    out
}

fn object_dimensions(
    container: &[u8],
    start: usize,
    name_offset: usize,
    kind: &str,
) -> Option<(Option<f64>, Option<f64>)> {
    let lookback = if kind == "barcode" { 8192 } else { 1024 };
    let values = runs(container, start.saturating_sub(lookback), name_offset);
    match kind {
        "text" => {
            let first = values.first()?;
            let paragraph = container.get(first.1 + 21) == Some(&1);
            let width = paragraph
                .then(|| i32_at(container, first.1 + 33))
                .flatten()
                .filter(|value| (10..40_000).contains(value))
                .map(|value| value as f64 * 0.0254);
            Some((width, None))
        }
        "barcode" => {
            let first = values.first()?;
            let second_end = wstr_at(container, first.1 + 1).map_or(first.1, |(_, end)| end);
            let bar_height = i32_at(container, second_end + 22)
                .filter(|value| (10..40_000).contains(value))
                .map(|value| value as f64 * 0.0254);
            Some((None, bar_height))
        }
        _ => None,
    }
}

struct ObjectGeometry {
    start: usize,
    x_mm: f64,
    y_mm: f64,
    rotation_deg: f64,
    reference_point: String,
}

fn object_geometry(container: &[u8], name_offset: usize) -> Option<ObjectGeometry> {
    let from = name_offset.saturating_sub(4096);
    let mut best: Option<(usize, usize, ObjectGeometry)> = None;
    let mut position = from;
    while position + 23 < name_offset {
        if container.get(position + 20..position + 23) != Some(&[0xFF, 0xFE, 0xFF]) {
            position += 1;
            continue;
        }
        let Some((path, path_end)) = wstr_at(container, position + 20) else {
            position += 1;
            continue;
        };
        if path_end > name_offset || path.is_empty() || name_offset.saturating_sub(path_end) > 512 {
            position += 1;
            continue;
        }
        let (Some(x), Some(y), Some(rotation)) = (
            i32_at(container, position),
            i32_at(container, position + 4),
            i32_at(container, position + 16),
        ) else {
            position += 1;
            continue;
        };
        if !(-50_000..200_000).contains(&x)
            || !(-50_000..200_000).contains(&y)
            || !(0..=3).contains(&rotation)
        {
            position += 1;
            continue;
        }
        let Some(anchor) = container.get(path_end + 19).copied() else {
            position += 1;
            continue;
        };
        let Some(reference_point) = reference_point(anchor) else {
            position += 1;
            continue;
        };
        let score = path.len() + usize::from(path.contains('.') || path.contains('\\')) * 1000;
        let better = best.as_ref().is_none_or(|(best_score, best_position, _)| {
            score > *best_score || (score == *best_score && position > *best_position)
        });
        if better {
            best = Some((
                score,
                position,
                ObjectGeometry {
                    start: position,
                    x_mm: x as f64 * 0.0254,
                    y_mm: y as f64 * 0.0254,
                    rotation_deg: rotation as f64 * 90.0,
                    reference_point: reference_point.to_string(),
                },
            ));
        }
        position += 1;
    }
    best.map(|(_, _, geometry)| geometry)
}

fn reference_point(index: u8) -> Option<&'static str> {
    Some(match index {
        0 => "TopLeft",
        1 => "TopCenter",
        2 => "TopRight",
        3 => "CenterLeft",
        4 => "Center",
        5 => "CenterRight",
        6 => "BottomLeft",
        7 => "BottomCenter",
        8 => "BottomRight",
        _ => return None,
    })
}

fn object_kind(name: &str) -> Option<&'static str> {
    const PREFIXES: &[(&str, &str)] = &[
        ("Text ", "text"),
        ("Barcode ", "barcode"),
        ("Bar Code ", "barcode"),
        ("Box ", "box"),
        ("Background Color ", "background_color"),
        ("Background Picture ", "background_picture"),
        ("Background Magnetic Stripe ", "background_magnetic_stripe"),
        ("Background ", "background"),
        ("RFID Antenna ", "rfid_antenna"),
        ("Copies ", "copies"),
        ("Serial Numbers ", "serial_numbers"),
        ("Layer ", "layer"),
        ("Template ", "template"),
        ("Form ", "form"),
    ];
    for (prefix, kind) in PREFIXES {
        if let Some(rest) = name.strip_prefix(prefix)
            && !rest.is_empty()
            && rest.chars().all(|character| character.is_ascii_digit())
        {
            return Some(kind);
        }
    }
    if name == "Data Entry Form" {
        return Some("data_entry_form");
    }
    None
}

fn meaningful_text(text: &str) -> bool {
    let mut has_alphanumeric = false;
    for character in text.chars() {
        if character == '\u{FFFD}'
            || (character.is_control() && !matches!(character, '\t' | '\r' | '\n'))
        {
            return false;
        }
        has_alphanumeric |= character.is_alphanumeric();
    }
    !text.trim().is_empty() && (has_alphanumeric || text.chars().count() > 3)
}

fn png_dimensions(png: &[u8]) -> Option<(u32, u32)> {
    if png.len() < 24 || !png.starts_with(PNG_SIGNATURE) {
        return None;
    }
    let width = u32::from_be_bytes(png[16..20].try_into().ok()?);
    let height = u32::from_be_bytes(png[20..24].try_into().ok()?);
    Some((width, height))
}

fn png_phys(png: &[u8]) -> Option<(u32, u32)> {
    if !png.starts_with(PNG_SIGNATURE) {
        return None;
    }
    let mut offset = 8;
    while offset + 12 <= png.len() {
        let length = u32::from_be_bytes(png[offset..offset + 4].try_into().ok()?) as usize;
        let kind = &png[offset + 4..offset + 8];
        if kind == b"pHYs" && length >= 9 && offset + 8 + length <= png.len() {
            let ppu_x = u32::from_be_bytes(png[offset + 8..offset + 12].try_into().ok()?);
            let ppu_y = u32::from_be_bytes(png[offset + 12..offset + 16].try_into().ok()?);
            let unit = png[offset + 16];
            if unit == 1 && ppu_x > 0 && ppu_y > 0 {
                return Some((ppu_x, ppu_y));
            }
        }
        offset += 12 + length;
    }
    None
}

#[cfg(test)]
mod tests {
    use super::*;
    use flate2::Compression;
    use flate2::write::ZlibEncoder;
    use image::{ImageFormat, RgbaImage};
    use std::io::Write;

    fn png(width: u32, height: u32) -> Vec<u8> {
        let image = RgbaImage::from_pixel(width, height, image::Rgba([255, 255, 255, 255]));
        let mut bytes = Vec::new();
        image::DynamicImage::ImageRgba8(image)
            .write_to(&mut std::io::Cursor::new(&mut bytes), ImageFormat::Png)
            .unwrap();
        bytes
    }

    fn utf16_value(value: &str) -> Vec<u8> {
        let units: Vec<u16> = value.encode_utf16().collect();
        assert!(units.len() < 255);
        let mut out = vec![0xFF, 0xFE, 0xFF, units.len() as u8];
        for unit in units {
            out.extend_from_slice(&unit.to_le_bytes());
        }
        out
    }

    fn fixture() -> Vec<u8> {
        let preview = png(78, 130);
        let mask = png(78, 130);
        let mut payload = b"<label>BarTender object model</label>".to_vec();
        payload.extend_from_slice(&utf16_value("ShareName"));
        payload.extend_from_slice(&utf16_value("产品标签"));
        let mut container = Vec::new();
        let mut encoder = ZlibEncoder::new(&mut container, Compression::default());
        encoder.write_all(&payload).unwrap();
        encoder.finish().unwrap();

        let mut out = Vec::new();
        out.extend_from_slice(MAGIC);
        out.extend_from_slice(b"Edition: 11.2, Version: 11.2.152793\r\n");
        out.extend_from_slice(END_META);
        out.extend_from_slice(&[0; 4]);
        out.extend_from_slice(&(preview.len() as u32).to_le_bytes());
        out.extend_from_slice(&preview);
        out.extend_from_slice(&[0; 8]);
        out.extend_from_slice(&(mask.len() as u32).to_le_bytes());
        out.extend_from_slice(&mask);
        out.extend_from_slice(&[0; 4]);
        out.extend_from_slice(ZLIB_PREFIX);
        out.extend_from_slice(&container);
        out
    }

    #[test]
    fn parses_header_without_end_meta_marker() {
        let mut data = fixture();
        let marker = find_sequence(&data, END_META, MAGIC.len()).unwrap();
        data.drain(marker..marker + END_META.len() + 4);
        let btw = BtwFile::parse(&data).unwrap();
        assert_eq!(btw.preview_dimensions().unwrap(), (78, 130));
        assert!(!btw.container.is_empty());
    }

    #[test]
    fn parses_previews_and_inflates_container() {
        let btw = BtwFile::parse(&fixture()).unwrap();
        assert_eq!(btw.preview_dimensions().unwrap(), (78, 130));
        assert!(btw.container_zlib);
        assert!(String::from_utf8_lossy(&btw.container).contains("BarTender object model"));
        assert!(btw.header_hint().unwrap().contains("11.2"));
    }

    #[test]
    fn recovers_utf16_and_ascii_object_strings() {
        let btw = BtwFile::parse(&fixture()).unwrap();
        let model = btw.object_model();
        assert!(model.ascii_count() >= 1);
        assert!(model.utf16_count() >= 2);
        assert!(model.strings.iter().any(|value| value.text == "ShareName"));
        assert!(model.strings.iter().any(|value| value.text == "产品标签"));
    }

    #[test]
    fn recovers_named_substring_pairs() {
        let mut container = utf16_value("Share Name");
        for index in 0..23 {
            container.extend_from_slice(&utf16_value(&format!("field{index}")));
        }
        let model = BtwObjectModel::parse(&container);
        assert_eq!(model.named_substrings.len(), 1);
        assert_eq!(model.named_substrings[0].marker, "ShareName");
        assert_eq!(model.named_substrings[0].name, "field0");
        assert_eq!(model.named_substrings[0].value, "field22");
    }

    #[test]
    fn maps_common_object_geometry() {
        let mut container = Vec::new();
        container.extend_from_slice(&2000i32.to_le_bytes());
        container.extend_from_slice(&1500i32.to_le_bytes());
        container.extend_from_slice(&0i32.to_le_bytes());
        container.extend_from_slice(&0i32.to_le_bytes());
        container.extend_from_slice(&1i32.to_le_bytes());
        container.extend_from_slice(&utf16_value("Root.MasterSelectedObject.DataSource"));
        let anchor = container.len() + 19;
        container.resize(anchor + 1, 0);
        container[anchor] = 2;
        container.extend_from_slice(&utf16_value("Text 1"));
        let model = BtwObjectModel::parse(&container);
        let object = model.objects.first().unwrap();
        assert!((object.x_mm.unwrap() - 50.8).abs() < 0.01);
        assert!((object.y_mm.unwrap() - 38.1).abs() < 0.01);
        assert_eq!(object.rotation_deg, Some(90.0));
        assert_eq!(object.reference_point.as_deref(), Some("TopRight"));
    }

    #[test]
    fn recovers_object_sections() {
        let mut container = utf16_value("Text 1");
        container.extend_from_slice(&utf16_value("Sample Text"));
        container.extend_from_slice(&utf16_value("Barcode 1"));
        container.extend_from_slice(&utf16_value("12345678"));
        let model = BtwObjectModel::parse(&container);
        assert_eq!(model.objects.len(), 2);
        assert_eq!(model.objects[0].name, "Text 1");
        assert_eq!(model.objects[0].kind, "text");
        assert_eq!(model.objects[0].values[0].text, "Sample Text");
        assert_eq!(model.objects[1].name, "Barcode 1");
        assert_eq!(model.objects[1].kind, "barcode");
    }

    fn barcode_object_with_values(values: &[&str]) -> BtwObject {
        BtwObject {
            offset: 0,
            start: None,
            name: "Barcode 1".to_string(),
            kind: "barcode".to_string(),
            values: values
                .iter()
                .map(|text| BtwString {
                    offset: 0,
                    encoding: BtwStringEncoding::Utf16Le,
                    text: (*text).to_string(),
                })
                .collect(),
            x_mm: None,
            y_mm: None,
            width_mm: None,
            height_mm: None,
            rotation_deg: None,
            reference_point: None,
        }
    }

    #[test]
    fn barcode_record_accepts_space_data_source_marker() {
        let object = barcode_object_with_values(&["Data Source", "IMBarcode"]);
        assert_eq!(barcode_record_value(&object).as_deref(), Some("IMBarcode"));
        let object = barcode_object_with_values(&["Screen Data", "ProductID", "DataSource"]);
        assert_eq!(barcode_record_value(&object).as_deref(), Some("ProductID"));
    }

    #[test]
    fn imports_native_text_and_barcode_objects() {
        let btw = BtwFile::parse(native_template()).unwrap();
        let document = btw.to_document_objects("native", None, 203.0).unwrap();
        assert_eq!(document.elements.len(), 2);
        let text = document
            .elements
            .iter()
            .find_map(|element| match element {
                Element::Text(value) => Some(value),
                _ => None,
            })
            .unwrap();
        assert_eq!(text.html, "Sample Text");
        assert!((text.base.x - 25.37).abs() < 0.5);
        assert!((text.base.y - 21.77).abs() < 0.5);
        let barcode = document
            .elements
            .iter()
            .find_map(|element| match element {
                Element::Barcode(value) => Some(value),
                _ => None,
            })
            .unwrap();
        assert_eq!(barcode.format, "CODE128");
        assert_eq!(barcode.value, "12345678");
        assert!((barcode.base.y - 45.82).abs() < 0.5);
    }

    #[test]
    fn top_level_objects_excludes_nested_sections() {
        let btw = BtwFile::parse(native_template()).unwrap();
        assert_eq!(btw.object_model().top_level_objects().len(), 2);
        let btw = BtwFile::parse(include_bytes!("../assets/native-template-code39.btw")).unwrap();
        assert_eq!(btw.object_model().top_level_objects().len(), 8);
    }

    #[test]
    fn native_object_import_detects_real_barcode_classes() {
        let btw = BtwFile::parse(include_bytes!("../assets/native-template-code39.btw")).unwrap();
        let document = btw.to_document_objects("code39", None, 203.0).unwrap();
        let formats: Vec<&str> = document
            .elements
            .iter()
            .filter_map(|element| match element {
                Element::Barcode(value) => Some(value.format.as_str()),
                _ => None,
            })
            .collect();
        assert!(formats.contains(&"PDF417"));
        assert!(formats.contains(&"CODE39"));

        let btw =
            BtwFile::parse(include_bytes!("../assets/native-template-datamatrix.btw")).unwrap();
        let document = btw.to_document_objects("datamatrix", None, 203.0).unwrap();
        assert!(document.elements.iter().any(|element| matches!(
            element,
            Element::Barcode(value) if value.format == "DATAMATRIX"
        )));
    }

    #[test]
    fn native_object_import_rejects_empty_object_stream() {
        let btw = BtwFile::parse(&fixture()).unwrap();
        assert!(btw.to_document_objects("empty", None, 203.0).is_err());
    }

    #[test]
    fn writes_native_text_and_code128_graph() {
        let doc = Document::from_json_str(
            r#"{"name":"native","page":{"w":60,"h":40},"elements":[
                {"type":"text","id":"t","x":5,"y":5,"w":30,"h":10,"html":"Native Text",
                 "font":"Arial","size":12,"bold":false,"align":"left","valign":"top","wrap":false},
                {"type":"barcode","id":"b","x":5,"y":20,"w":40,"h":10,"format":"CODE128",
                 "value":"NEW123","showText":false}
            ]}"#,
        )
        .unwrap();
        let preview = png(60, 40);
        let bytes = write_native_document(&doc, &preview, &preview).unwrap();
        let btw = BtwFile::parse(&bytes).unwrap();
        assert_eq!(btw.preview_dimensions().unwrap(), (60, 40));
        let model = btw.object_model();
        assert!(
            model
                .strings
                .iter()
                .any(|value| value.text == "Native Text")
        );
        assert!(model.strings.iter().any(|value| value.text == "NEW123"));
    }

    #[test]
    fn writes_multiple_native_text_objects() {
        let doc = Document::from_json_str(
            r#"{"name":"multi","page":{"w":60,"h":40},"elements":[
                {"type":"text","id":"t1","x":5,"y":5,"w":20,"h":8,"html":"First",
                 "font":"Arial","size":10,"bold":false,"align":"left","valign":"top","wrap":false},
                {"type":"text","id":"t2","x":5,"y":15,"w":20,"h":8,"html":"Second",
                 "font":"Arial","size":10,"bold":false,"align":"left","valign":"top","wrap":false},
                {"type":"barcode","id":"b","x":7.9,"y":20,"w":25,"h":10,"format":"DATAMATRIX",
                 "value":"MULTI123","showText":false}
            ]}"#,
        )
        .unwrap();
        let preview = png(60, 40);
        let bytes = write_native_document(&doc, &preview, &preview).unwrap();
        let btw = BtwFile::parse(&bytes).unwrap();
        let model = btw.object_model();
        assert!(model.strings.iter().any(|value| value.text == "First"));
        assert!(model.strings.iter().any(|value| value.text == "Second"));
        assert!(model.strings.iter().any(|value| value.text == "MULTI123"));
        assert!(
            !model
                .strings
                .iter()
                .any(|value| value.text == "AZ:8W6ANG7WQ5G4DOAFEU6IFXJNJ4")
        );
    }

    #[test]
    fn writes_named_substring_barcode_values() {
        let doc = Document::from_json_str(
            r#"{"name":"named","page":{"w":100,"h":35},"elements":[
                {"type":"barcode","id":"b1","x":7.9,"y":20,"w":25,"h":10,"format":"DATAMATRIX",
                 "value":"BAR-0","showText":false},
                {"type":"barcode","id":"b2","x":33.7,"y":11.3,"w":40,"h":10,"format":"CODE128",
                 "value":"BAR-1","showText":false}
            ]}"#,
        )
        .unwrap();
        let preview = png(60, 40);
        let bytes =
            write_native_document_with_template(native_multi_template(), &doc, &preview, &preview)
                .unwrap();
        let btw = BtwFile::parse(&bytes).unwrap();
        let model = btw.object_model();
        assert!(model.strings.iter().any(|value| value.text == "BAR-0"));
        assert!(model.strings.iter().any(|value| value.text == "BAR-1"));
        assert!(
            !model
                .strings
                .iter()
                .any(|value| value.text == "AZ:8W6ANG7WQ5G4DOAFEU6IFXJNJ4")
        );
    }

    #[test]
    fn writes_native_code39_from_real_template() {
        let doc = Document::from_json_str(
            r#"{"name":"code39","page":{"w":60,"h":40},"elements":[
                {"type":"text","id":"t","x":5,"y":5,"w":25,"h":8,"html":"Code 39",
                 "font":"Arial","size":10,"bold":false,"align":"left","valign":"top","wrap":false},
                {"type":"barcode","id":"b","x":5,"y":20,"w":40,"h":10,"format":"CODE39",
                 "value":"CODE39-123","showText":false}
            ]}"#,
        )
        .unwrap();
        let preview = png(60, 40);
        let bytes = write_native_document(&doc, &preview, &preview).unwrap();
        let btw = BtwFile::parse(&bytes).unwrap();
        assert!(
            btw.container
                .windows(18)
                .any(|window| window == b"BcC39FullAsciiData")
        );
        let model = btw.object_model();
        assert!(model.strings.iter().any(|value| value.text == "Code 39"));
        assert!(model.strings.iter().any(|value| value.text == "CODE39-123"));
    }

    #[test]
    fn writes_native_datamatrix_template() {
        let doc = Document::from_json_str(
            r#"{"name":"dm","page":{"w":60,"h":40},"elements":[
                {"type":"text","id":"t","x":5,"y":5,"w":25,"h":8,"html":"DataMatrix",
                 "font":"Arial","size":10,"bold":false,"align":"left","valign":"top","wrap":false},
                {"type":"barcode","id":"b","x":5,"y":20,"w":30,"h":15,"format":"DATAMATRIX",
                 "value":"DM123","showText":false}
            ]}"#,
        )
        .unwrap();
        let preview = png(60, 40);
        let bytes = write_native_document(&doc, &preview, &preview).unwrap();
        let btw = BtwFile::parse(&bytes).unwrap();
        assert!(
            btw.container
                .windows(16)
                .any(|window| window == b"BcDatamatrixData")
        );
        let model = btw.object_model();
        assert!(model.strings.iter().any(|value| value.text == "DataMatrix"));
        assert!(model.strings.iter().any(|value| value.text == "DM123"));
    }

    #[test]
    fn writes_and_reads_embedded_document_roundtrip() {
        let doc =
            Document::from_json_str(r#"{"name":"Roundtrip","page":{"w":60,"h":40},"elements":[]}"#)
                .unwrap();
        let preview = png(60, 40);
        let mask = png(60, 40);
        let mut container = b"BTWJSON/1\n".to_vec();
        container.extend_from_slice(&serde_json::to_vec(&doc).unwrap());
        let path = std::env::temp_dir().join("labelforge-editable-export.btw");
        BtwFile::write_export(&path, &preview, &mask, &container).unwrap();
        let btw = BtwFile::parse(&std::fs::read(&path).unwrap()).unwrap();
        let imported = btw.to_document_preferred("fallback", None, 203.0).unwrap();
        assert_eq!(imported.name, "Roundtrip");
        assert_eq!(imported.page.w, 60.0);
        let _ = std::fs::remove_file(path);
    }

    #[test]
    fn writes_preview_backed_btw_roundtrip() {
        let preview = png(60, 40);
        let mask = png(60, 40);
        let path = std::env::temp_dir().join("labelforge-preview-export.btw");
        BtwFile::write_export(&path, &preview, &mask, b"BTWJSON/1\n{}").unwrap();
        let btw = BtwFile::parse(&std::fs::read(&path).unwrap()).unwrap();
        assert_eq!(btw.preview_dimensions().unwrap(), (60, 40));
        assert_eq!(btw.container, b"BTWJSON/1\n{}");
        let _ = std::fs::remove_file(path);
    }

    #[test]
    fn accepts_spaced_magic_used_by_real_files() {
        let mut data = fixture();
        data.splice(0..MAGIC.len(), MAGIC_SPACED.iter().copied());
        let btw = BtwFile::parse(&data).unwrap();
        assert_eq!(btw.preview_dimensions().unwrap(), (78, 130));
    }

    #[test]
    fn rejects_foreign_files() {
        assert!(matches!(
            BtwFile::parse(b"not a btw"),
            Err(BtwError::NotBtw)
        ));
    }

    #[test]
    fn builds_flat_preview_document() {
        let btw = BtwFile::parse(&fixture()).unwrap();
        let doc = btw
            .to_document("Imported", Some((78.0, 130.0)), 203.0)
            .unwrap();
        assert_eq!(doc.page.w, 78.0);
        assert_eq!(doc.elements.len(), 1);
        assert!(matches!(doc.elements[0], Element::Image(_)));
        assert!(
            doc.to_json_string()
                .unwrap()
                .contains("data:image/png;base64,")
        );
    }

    #[test]
    fn parses_page_sizes() {
        assert_eq!(parse_page_size("78x130").unwrap(), (78.0, 130.0));
        assert_eq!(parse_page_size("60, 40").unwrap(), (60.0, 40.0));
        assert!(parse_page_size("wide").is_err());
    }
}
