//! Document model for the pure-Rust label studio.
//!
//! The model deliberately keeps all geometry in millimetres. Rasterisation is
//! the only place that converts to device pixels, which keeps screen previews
//! and 203/300/600 dpi printer output consistent.

pub mod epc;
pub mod expr;

pub use expr::{ResolveContext, local_now, resolve_text};

use serde::{Deserialize, Serialize};
use std::path::Path;

pub const MM_PER_INCH: f64 = 25.4;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Unit {
    Millimetre,
    Point,
    Pixel,
}

impl Unit {
    pub fn to_mm(self, value: f64, dpi: f64) -> f64 {
        match self {
            Self::Millimetre => value,
            Self::Point => value * MM_PER_INCH / 72.0,
            Self::Pixel => value * MM_PER_INCH / dpi,
        }
    }
}

/// Convert millimetres to device pixels at `dpi`.
pub fn mm_to_px(mm: f64, dpi: f64) -> f64 {
    mm * dpi / MM_PER_INCH
}

/// Convert device pixels to millimetres at `dpi`.
pub fn px_to_mm(px: f64, dpi: f64) -> f64 {
    px * MM_PER_INCH / dpi
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Page {
    pub w: f64,
    pub h: f64,
    #[serde(default = "default_background")]
    pub bg: String,
    #[serde(default, rename = "printRotate")]
    pub print_rotate: String,
}

fn default_background() -> String {
    "#FFFFFF".to_string()
}

impl Default for Page {
    fn default() -> Self {
        Self {
            w: 100.0,
            h: 50.0,
            bg: default_background(),
            print_rotate: "auto".to_string(),
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize, Default)]
pub struct ElementBase {
    #[serde(default)]
    pub id: String,
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub group: String,
    #[serde(default)]
    pub x: f64,
    #[serde(default)]
    pub y: f64,
    #[serde(default)]
    pub w: f64,
    #[serde(default)]
    pub h: f64,
    #[serde(default)]
    pub rot: f64,
    #[serde(default, rename = "flipH", skip_serializing_if = "is_false")]
    pub flip_h: bool,
    #[serde(default, rename = "flipV", skip_serializing_if = "is_false")]
    pub flip_v: bool,
    #[serde(default)]
    pub hidden: bool,
    #[serde(default)]
    pub locked: bool,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct TextElement {
    #[serde(flatten)]
    pub base: ElementBase,
    #[serde(default)]
    pub html: String,
    #[serde(default = "default_font")]
    pub font: String,
    #[serde(default = "default_text_size")]
    pub size: f64,
    #[serde(default = "default_colour")]
    pub color: String,
    #[serde(default)]
    pub bold: bool,
    #[serde(default)]
    pub italic: bool,
    #[serde(default)]
    pub underline: bool,
    #[serde(default = "default_align")]
    pub align: String,
    #[serde(default = "default_dir")]
    pub dir: String,
    #[serde(default = "default_valign")]
    pub valign: String,
    #[serde(default, rename = "lineHeight")]
    pub line_height: f64,
    #[serde(default, rename = "letterSpacing")]
    pub letter_spacing: f64,
    #[serde(default = "default_pad")]
    pub pad: [f64; 4],
    #[serde(default = "default_true")]
    pub wrap: bool,
    #[serde(default)]
    pub fit: bool,
    #[serde(default)]
    pub fill: Option<String>,
    #[serde(default)]
    pub stroke: Option<String>,
    #[serde(default, rename = "strokeW")]
    pub stroke_w: f64,
    #[serde(default)]
    pub radius: f64,
}

fn default_font() -> String {
    "Microsoft YaHei".to_string()
}
fn default_text_size() -> f64 {
    12.0
}
fn default_colour() -> String {
    "#000000".to_string()
}
fn default_align() -> String {
    "left".to_string()
}
fn default_dir() -> String {
    "auto".to_string()
}
fn default_valign() -> String {
    "top".to_string()
}
fn default_pad() -> [f64; 4] {
    [0.5, 0.5, 0.5, 0.5]
}
fn default_true() -> bool {
    true
}

fn is_false(value: &bool) -> bool {
    !*value
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ShapeElement {
    #[serde(flatten)]
    pub base: ElementBase,
    #[serde(default = "default_shape")]
    pub shape: String,
    #[serde(default)]
    pub fill: Option<String>,
    #[serde(default)]
    pub stroke: Option<String>,
    #[serde(default, rename = "strokeW")]
    pub stroke_w: f64,
    #[serde(default)]
    pub radius: f64,
    #[serde(default)]
    pub dash: Option<String>,
}

fn default_shape() -> String {
    "rect".to_string()
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct LineElement {
    #[serde(flatten)]
    pub base: ElementBase,
    #[serde(default)]
    pub x1: f64,
    #[serde(default)]
    pub y1: f64,
    #[serde(default)]
    pub x2: f64,
    #[serde(default)]
    pub y2: f64,
    #[serde(default)]
    pub stroke: String,
    #[serde(default, rename = "strokeW")]
    pub stroke_w: f64,
    #[serde(default)]
    pub dash: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct BarcodeElement {
    #[serde(flatten)]
    pub base: ElementBase,
    #[serde(default = "default_barcode_format")]
    pub format: String,
    #[serde(default)]
    pub value: String,
    #[serde(default, rename = "showText")]
    pub show_text: bool,
    #[serde(default = "default_text_size", rename = "textSize")]
    pub text_size: f64,
    #[serde(default = "default_font")]
    pub font: String,
    #[serde(default = "default_colour")]
    pub color: String,
}

fn default_barcode_format() -> String {
    "CODE128".to_string()
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct QrElement {
    #[serde(flatten)]
    pub base: ElementBase,
    #[serde(default)]
    pub value: String,
    #[serde(default = "default_ecc")]
    pub ecc: String,
    #[serde(default = "default_colour")]
    pub color: String,
}

fn default_ecc() -> String {
    "M".to_string()
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ImageElement {
    #[serde(flatten)]
    pub base: ElementBase,
    #[serde(default)]
    pub src: String,
    #[serde(default)]
    pub fit: Option<String>,
    #[serde(default)]
    pub crop: Option<[f64; 4]>,
    #[serde(default)]
    pub opacity: Option<f64>,
}

#[derive(Debug, Clone, Serialize, Deserialize, Default)]
pub struct TableColumn {
    #[serde(default)]
    pub title: String,
    /// Column width in millimetres; 0 distributes the remaining width.
    #[serde(default)]
    pub width: f64,
    /// Optional data field name used by future data-bound tables.
    #[serde(default)]
    pub field: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct TableElement {
    #[serde(flatten)]
    pub base: ElementBase,
    #[serde(default)]
    pub columns: Vec<TableColumn>,
    #[serde(default)]
    pub rows: Vec<Vec<String>>,
    #[serde(default = "default_font")]
    pub font: String,
    #[serde(default = "default_text_size")]
    pub size: f64,
    #[serde(default = "default_colour")]
    pub color: String,
    #[serde(default = "default_true")]
    pub header: bool,
    #[serde(default = "default_true")]
    pub header_bold: bool,
    #[serde(default)]
    pub header_fill: Option<String>,
    #[serde(default)]
    pub grid: Option<String>,
    #[serde(default)]
    pub row_height: f64,
    #[serde(default = "default_table_pad")]
    pub pad: f64,
}

fn default_table_pad() -> f64 {
    0.8
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct PathElement {
    #[serde(flatten)]
    pub base: ElementBase,
    #[serde(default)]
    pub d: String,
    #[serde(default)]
    pub vw: f64,
    #[serde(default)]
    pub vh: f64,
    #[serde(default)]
    pub fill: Option<String>,
    #[serde(default)]
    pub stroke: Option<String>,
    #[serde(default, rename = "strokeW")]
    pub stroke_w: f64,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(tag = "type", rename_all = "lowercase")]
pub enum Element {
    Text(TextElement),
    Shape(ShapeElement),
    Line(LineElement),
    Barcode(BarcodeElement),
    Qr(QrElement),
    Image(ImageElement),
    Path(PathElement),
    Table(TableElement),
}

impl Element {
    pub fn base(&self) -> &ElementBase {
        match self {
            Self::Text(e) => &e.base,
            Self::Shape(e) => &e.base,
            Self::Line(e) => &e.base,
            Self::Barcode(e) => &e.base,
            Self::Qr(e) => &e.base,
            Self::Image(e) => &e.base,
            Self::Path(e) => &e.base,
            Self::Table(e) => &e.base,
        }
    }

    pub fn base_mut(&mut self) -> &mut ElementBase {
        match self {
            Self::Text(e) => &mut e.base,
            Self::Shape(e) => &mut e.base,
            Self::Line(e) => &mut e.base,
            Self::Barcode(e) => &mut e.base,
            Self::Qr(e) => &mut e.base,
            Self::Image(e) => &mut e.base,
            Self::Path(e) => &mut e.base,
            Self::Table(e) => &mut e.base,
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Variable {
    #[serde(default)]
    pub name: String,
    #[serde(default)]
    pub value: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Document {
    #[serde(default)]
    pub name: String,
    #[serde(default)]
    pub page: Page,
    #[serde(default = "default_version")]
    pub version: u32,
    #[serde(default)]
    pub elements: Vec<Element>,
    #[serde(default)]
    pub variables: Vec<Variable>,
    #[serde(default = "default_kind")]
    pub kind: String,
    #[serde(default)]
    pub uid: String,
    #[serde(default)]
    pub saved: String,
}

fn default_version() -> u32 {
    1
}
fn default_kind() -> String {
    "label".to_string()
}

impl Default for Document {
    fn default() -> Self {
        Self {
            name: "New label".to_string(),
            page: Page::default(),
            version: 1,
            elements: Vec::new(),
            variables: Vec::new(),
            kind: default_kind(),
            uid: String::new(),
            saved: String::new(),
        }
    }
}

impl Document {
    pub fn from_json_str(text: &str) -> Result<Self, serde_json::Error> {
        serde_json::from_str(text)
    }

    pub fn to_json_string(&self) -> Result<String, serde_json::Error> {
        serde_json::to_string_pretty(self)
    }

    pub fn load(path: impl AsRef<Path>) -> Result<Self, Box<dyn std::error::Error>> {
        let text = std::fs::read_to_string(path)?;
        Ok(Self::from_json_str(&text)?)
    }

    pub fn save(&self, path: impl AsRef<Path>) -> Result<(), Box<dyn std::error::Error>> {
        std::fs::write(path, self.to_json_string()?)?;
        Ok(())
    }

    /// Merge a master page: master elements are drawn first, master variables are
    /// defaults and label variables override them. Page sizes must match.
    pub fn merge_master(&self, master: &Document) -> Result<Self, String> {
        if (self.page.w - master.page.w).abs() > 0.01 || (self.page.h - master.page.h).abs() > 0.01
        {
            return Err(format!(
                "master page {:.2}x{:.2} mm does not match label {:.2}x{:.2} mm",
                master.page.w, master.page.h, self.page.w, self.page.h
            ));
        }
        let mut merged = self.clone();
        let mut elements = master.elements.clone();
        elements.append(&mut merged.elements);
        merged.elements = elements;
        let mut variables = master.variables.clone();
        for variable in &self.variables {
            match variables
                .iter_mut()
                .find(|existing| existing.name == variable.name)
            {
                Some(existing) => existing.value = variable.value.clone(),
                None => variables.push(variable.clone()),
            }
        }
        merged.variables = variables;
        Ok(merged)
    }

    /// Width of one label in device pixels at `dpi`.
    pub fn width_px(&self, dpi: f64) -> u32 {
        (mm_to_px(self.page.w, dpi).ceil() as u32).max(1)
    }

    /// Height of one label in device pixels at `dpi`.
    pub fn height_px(&self, dpi: f64) -> u32 {
        (mm_to_px(self.page.h, dpi).ceil() as u32).max(1)
    }
}
