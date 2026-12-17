//! Barcode and QR encoding.
//!
//! 1D formats use `barcoders`; QR uses `qrcode`. Both produce module/bit
//! vectors, never images, so the renderer can keep every edge aligned to the
//! printer dot grid.

mod maxicode;
mod rs_gf64;

use barcoders::sym::{
    codabar::Codabar, code11::Code11, code39::Code39, code93::Code93, code128::Code128, ean8::EAN8,
    ean13::EAN13, tf::TF,
};
use qrcode::{Color as QrColor, EcLevel, QrCode};
use thiserror::Error;

#[derive(Debug, Error)]
pub enum BarcodeError {
    #[error("unsupported barcode format: {0}")]
    Unsupported(String),
    #[error("invalid barcode data: {0}")]
    Invalid(String),
    #[error("QR code error: {0}")]
    Qr(String),
}

/// A 2D symbol matrix; `true` means a dark module.
#[derive(Debug, Clone)]
pub struct QrMatrix {
    pub width: usize,
    pub height: usize,
    pub modules: Vec<bool>,
}

/// A fixed hexagonal grid (MaxiCode): odd rows are offset by half a module.
#[derive(Debug, Clone)]
pub struct HexMatrix {
    pub cols: usize,
    pub rows: usize,
    pub modules: Vec<bool>,
}

impl HexMatrix {
    pub fn is_on(&self, row: usize, col: usize) -> bool {
        if row >= self.rows || col >= self.cols {
            return false;
        }
        self.modules[row * self.cols + col]
    }
}

/// Output of the extended BWIPP-backed encoders.
#[derive(Debug, Clone)]
pub enum BarcodeSymbol {
    /// One bit per module, `true` = dark.
    Linear(Vec<u8>),
    /// Square-module matrix (DataBar Stacked, etc.).
    Matrix(QrMatrix),
    /// MaxiCode hexagonal grid.
    Hex(HexMatrix),
}

impl QrMatrix {
    pub fn is_dark(&self, x: usize, y: usize) -> bool {
        if x >= self.width || y >= self.height {
            return false;
        }
        self.modules
            .get(y * self.width + x)
            .copied()
            .unwrap_or(false)
    }
}

fn code39_full_ascii(value: &str) -> Result<String, BarcodeError> {
    let mut out = String::with_capacity(value.len() * 2);
    for ch in value.chars() {
        let mapped = match ch {
            ' ' | '-' | '.' | '$' | '/' | '+' | '%' => ch.to_string(),
            '0'..='9' | 'A'..='Z' => ch.to_string(),
            'a'..='z' => format!("+{}", ch.to_ascii_uppercase()),
            '\0' => "%U".to_string(),
            '\u{1}'..='\u{1a}' => format!("${}", (b'A' + (ch as u8 - 1)) as char),
            '\u{1b}' => "%A".to_string(),
            '\u{1c}' => "%B".to_string(),
            '\u{1d}' => "%C".to_string(),
            '\u{1e}' => "%D".to_string(),
            '\u{1f}' => "%E".to_string(),
            '!' => "/A".to_string(),
            '"' => "/B".to_string(),
            '#' => "/C".to_string(),
            '&' => "/F".to_string(),
            '\'' => "/G".to_string(),
            '(' => "/H".to_string(),
            ')' => "/I".to_string(),
            '*' => "/J".to_string(),
            ',' => "/L".to_string(),
            ':' => "/Z".to_string(),
            ';' => "%F".to_string(),
            '<' => "%G".to_string(),
            '=' => "%H".to_string(),
            '>' => "%I".to_string(),
            '?' => "%J".to_string(),
            '@' => "%V".to_string(),
            '[' => "%K".to_string(),
            '\\' => "%L".to_string(),
            ']' => "%M".to_string(),
            '^' => "%N".to_string(),
            '_' => "%O".to_string(),
            '`' => "%W".to_string(),
            '{' => "%P".to_string(),
            '|' => "%Q".to_string(),
            '}' => "%R".to_string(),
            '~' => "%S".to_string(),
            '\u{7f}' => "%T".to_string(),
            _ => {
                return Err(BarcodeError::Invalid(format!(
                    "Code 39 cannot encode character U+{:04X}",
                    ch as u32
                )));
            }
        };
        out.push_str(&mapped);
    }
    Ok(out)
}

/// Encode a 1D barcode into a vector of bits (`1` = bar, `0` = space).
pub fn encode_1d(format: &str, value: &str) -> Result<Vec<u8>, BarcodeError> {
    let format = format.trim().to_ascii_uppercase().replace(['-', ' '], "");
    let value = value.trim();
    if value.is_empty() {
        return Err(BarcodeError::Invalid("empty value".to_string()));
    }
    match format.as_str() {
        "CODE128" => {
            // barcoders uses Unicode sentinels to select a Code 128 start set:
            // `Ɓ` = Code Set B (printable ASCII, the common case).
            let data = if value.starts_with(['À', 'Ɓ', 'Ć']) {
                value.to_string()
            } else {
                format!("Ɓ{value}")
            };
            Ok(Code128::new(&data)
                .map_err(|e| BarcodeError::Invalid(e.to_string()))?
                .encode())
        }
        "GS1-128" | "GS1128" | "GS1" => {
            let data = format!("ƁŹ{value}");
            Ok(Code128::new(&data)
                .map_err(|e| BarcodeError::Invalid(e.to_string()))?
                .encode())
        }
        "CODE39" => {
            let expanded = code39_full_ascii(value)?;
            Ok(Code39::new(&expanded)
                .map_err(|e| BarcodeError::Invalid(e.to_string()))?
                .encode())
        }
        "CODE93" => Ok(Code93::new(value)
            .map_err(|e| BarcodeError::Invalid(e.to_string()))?
            .encode()),
        "CODE11" => Ok(Code11::new(value)
            .map_err(|e| BarcodeError::Invalid(e.to_string()))?
            .encode()),
        "CODABAR" => Ok(Codabar::new(value)
            .map_err(|e| BarcodeError::Invalid(e.to_string()))?
            .encode()),
        "EAN13" | "EAN" => Ok(EAN13::new(value)
            .map_err(|e| BarcodeError::Invalid(e.to_string()))?
            .encode()),
        "EAN8" => Ok(EAN8::new(value)
            .map_err(|e| BarcodeError::Invalid(e.to_string()))?
            .encode()),
        "UPC" | "UPCA" | "UPCA12" => {
            // UPC-A is EAN-13 with a leading zero. BarTender's `Value` for a
            // UPC-A object is the 11-digit payload and its check digit is
            // computed by the symbology, so accept both 11 and 12 digits.
            let digits: String = value.chars().filter(|c| c.is_ascii_digit()).collect();
            if !matches!(digits.len(), 11 | 12) {
                return Err(BarcodeError::Invalid(
                    "UPC-A needs 11 or 12 digits".to_string(),
                ));
            }
            Ok(EAN13::new(format!("0{digits}"))
                .map_err(|e| BarcodeError::Invalid(e.to_string()))?
                .encode())
        }
        "ITF" | "ITF14" | "INTERLEAVED2OF5" => Ok(TF::interleaved(value)
            .map_err(|e| BarcodeError::Invalid(e.to_string()))?
            .encode()),
        other => Err(BarcodeError::Unsupported(other.to_string())),
    }
}

/// Encode a QR symbol at the requested error-correction level (`L`, `M`, `Q`, `H`).
pub fn encode_qr(value: &str, ecc: &str) -> Result<QrMatrix, BarcodeError> {
    let level = match ecc.trim().to_ascii_uppercase().as_str() {
        "L" => EcLevel::L,
        "Q" => EcLevel::Q,
        "H" => EcLevel::H,
        _ => EcLevel::M,
    };
    let code = QrCode::with_error_correction_level(value.as_bytes(), level)
        .map_err(|e| BarcodeError::Qr(e.to_string()))?;
    let width = code.width();
    let modules = code
        .to_colors()
        .into_iter()
        .map(|c| c == QrColor::Dark)
        .collect();
    Ok(QrMatrix {
        width,
        height: width,
        modules,
    })
}

/// Encode a Data Matrix (ECC 200) symbol.
pub fn encode_datamatrix(value: &str) -> Result<QrMatrix, BarcodeError> {
    let code = datamatrix::DataMatrix::encode_str(value, datamatrix::SymbolList::default())
        .map_err(|e| BarcodeError::Invalid(format!("{e:?}")))?;
    let bitmap = code.bitmap();
    Ok(QrMatrix {
        width: bitmap.width(),
        height: bitmap.height(),
        modules: bitmap.bits().to_vec(),
    })
}

/// Encode PDF417 or Aztec through rxing (Apache-2.0).
pub fn encode_rxing(format: &str, value: &str) -> Result<QrMatrix, BarcodeError> {
    use rxing::{BarcodeFormat, MultiFormatWriter, Writer};
    let (format, width, height) = match format.trim().to_ascii_uppercase().as_str() {
        "PDF417" | "PDF_417" => (BarcodeFormat::PDF_417, 300, 150),
        "AZTEC" => (BarcodeFormat::AZTEC, 200, 200),
        other => return Err(BarcodeError::Unsupported(other.to_string())),
    };
    let matrix = MultiFormatWriter
        .encode(value, &format, width, height)
        .map_err(|e| BarcodeError::Invalid(e.to_string()))?;
    let width = matrix.width() as usize;
    let height = matrix.height() as usize;
    let mut modules = Vec::with_capacity(width * height);
    for y in 0..height {
        for x in 0..width {
            modules.push(matrix.get(x as u32, y as u32));
        }
    }
    Ok(QrMatrix {
        width,
        height,
        modules,
    })
}

/// Encode formats not covered by the original barcoders/rxing path:
/// GS1 DataBar family (BWIPP port) and MaxiCode.
///
/// Returns `Ok(None)` when `format` is not one of these formats, so callers
/// can fall through to the existing encoder.
pub fn encode_special(format: &str, value: &str) -> Result<Option<BarcodeSymbol>, BarcodeError> {
    use barcodes::common::traits::BarcodeEncoder;
    use barcodes::common::types::Encoded as BwEncoded;

    let normalized = format.trim().to_ascii_uppercase().replace(['_', ' '], "-");
    let value = value.trim();

    if let Some(mode) = match normalized.as_str() {
        "MAXICODE" | "MAXI-CODE" | "MAXICODE4" => Some(4u8),
        "MAXICODE2" => Some(2u8),
        "MAXICODE3" => Some(3u8),
        "MAXICODE5" => Some(5u8),
        "MAXICODE6" => Some(6u8),
        _ => None,
    } {
        let symbol = match mode {
            2 => maxicode::encode_mode_2(value.as_bytes()),
            3 => maxicode::encode_mode_3(value.as_bytes()),
            4 => maxicode::encode_mode_4(value.as_bytes()),
            5 => maxicode::encode_mode_5(value.as_bytes()),
            _ => maxicode::encode_mode_6(value.as_bytes()),
        }
        .map_err(|error| BarcodeError::Invalid(error.to_string()))?;
        let cols = symbol.cols();
        let rows = symbol.rows();
        let mut modules = Vec::with_capacity(cols * rows);
        for row in 0..rows {
            for col in 0..cols {
                modules.push(symbol.is_on(row, col));
            }
        }
        return Ok(Some(BarcodeSymbol::Hex(HexMatrix {
            cols,
            rows,
            modules,
        })));
    }

    let mut buffer = vec![false; 8192];
    let encoded = match normalized.as_str() {
        "DATABAR" | "GS1-DATABAR" | "RSS14" | "DATABAR-OMNI" => {
            barcodes::gs1::databar::DataBar::encode_into(value, &mut buffer)
        }
        "DATABAR-LIMITED" => {
            barcodes::gs1::databar::DataBarLimited::encode_into(value, &mut buffer)
        }
        "DATABAR-STACKED" => {
            barcodes::gs1::databar::DataBarStacked::encode_into(value, &mut buffer)
        }
        "DATABAR-STACKED-OMNI" | "DATABAR-STACKED-OMNIDIRECTIONAL" => {
            barcodes::gs1::databar::DataBarStackedOmni::encode_into(value, &mut buffer)
        }
        "DATABAR-EXPANDED" | "GS1-DATABAR-EXPANDED" => {
            barcodes::gs1::databar_expanded::DataBarExpanded::encode_into(value, &mut buffer)
        }
        "DATABAR-EXPANDED-STACKED" => {
            barcodes::gs1::databar_expanded::DataBarExpandedStacked::encode_into(value, &mut buffer)
        }
        _ => return Ok(None),
    }
    .map_err(|error| BarcodeError::Invalid(format!("{error:?}")))?;
    Ok(Some(match encoded {
        BwEncoded::Linear { len, .. } => {
            BarcodeSymbol::Linear(buffer[..len].iter().map(|&module| module as u8).collect())
        }
        BwEncoded::Matrix { width, height } => BarcodeSymbol::Matrix(QrMatrix {
            width,
            height,
            modules: buffer[..width * height].to_vec(),
        }),
    }))
}

/// Encode a GS1 DataMatrix (FNC1 in the first position).
pub fn encode_gs1_datamatrix(value: &str) -> Result<QrMatrix, BarcodeError> {
    let code =
        datamatrix::DataMatrix::encode_gs1(value.as_bytes(), datamatrix::SymbolList::default())
            .map_err(|e| BarcodeError::Invalid(format!("{e:?}")))?;
    let bitmap = code.bitmap();
    Ok(QrMatrix {
        width: bitmap.width(),
        height: bitmap.height(),
        modules: bitmap.bits().to_vec(),
    })
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Gs1Element {
    pub ai: String,
    pub value: String,
}

/// Parse the common GS1 Application Identifier strings used in UDI labels.
/// Variable-length fields end at ASCII GS (`\u{1d}`) or end of input.
pub fn parse_gs1(data: &str) -> Result<Vec<Gs1Element>, String> {
    let data = data.trim();
    if data.is_empty() {
        return Err("empty GS1 data".to_string());
    }
    let mut out = Vec::new();
    let mut rest = data;
    while !rest.is_empty() {
        if rest.len() < 2 {
            return Err("truncated GS1 AI".to_string());
        }
        let (ai_len, fixed_len, variable) = if rest.starts_with("00") {
            (2, Some(18), false)
        } else if rest.starts_with("01") || rest.starts_with("02") {
            (2, Some(14), false)
        } else if matches!(&rest[..2], "10" | "20" | "21" | "22" | "30" | "37") {
            (2, None, true)
        } else if matches!(&rest[..2], "11" | "12" | "13" | "15" | "17") {
            (2, Some(6), false)
        } else if rest.starts_with("410")
            || rest.starts_with("411")
            || rest.starts_with("412")
            || rest.starts_with("413")
            || rest.starts_with("414")
            || rest.starts_with("415")
            || rest.starts_with("416")
            || rest.starts_with("417")
        {
            (3, Some(13), false)
        } else if rest.len() >= 3
            && matches!(
                &rest[..3],
                "240"
                    | "241"
                    | "242"
                    | "250"
                    | "251"
                    | "253"
                    | "254"
                    | "400"
                    | "401"
                    | "402"
                    | "403"
                    | "420"
                    | "421"
                    | "423"
                    | "427"
            )
        {
            (3, None, true)
        } else if rest.starts_with("7001")
            || rest.starts_with("7002")
            || rest.starts_with("7003")
            || rest.starts_with("7004")
            || rest.starts_with("7005")
            || rest.starts_with("7006")
            || rest.starts_with("7007")
            || rest.starts_with("7008")
            || rest.starts_with("7009")
            || rest.starts_with("7010")
        {
            (4, None, true)
        } else {
            return Err(format!("unsupported or unknown AI at: {rest}"));
        };
        if rest.len() < ai_len {
            return Err("truncated GS1 AI".to_string());
        }
        let ai = rest[..ai_len].to_string();
        rest = &rest[ai_len..];
        if variable {
            let end = rest.find('\u{1d}').unwrap_or(rest.len());
            let value = rest[..end].to_string();
            if value.is_empty() {
                return Err(format!("empty GS1 value for AI {ai}"));
            }
            out.push(Gs1Element { ai, value });
            rest = if end < rest.len() {
                &rest[end + 1..]
            } else {
                ""
            };
        } else {
            let len = fixed_len.unwrap();
            if rest.len() < len {
                return Err(format!("truncated GS1 value for AI {ai}"));
            }
            out.push(Gs1Element {
                ai,
                value: rest[..len].to_string(),
            });
            rest = &rest[len..];
        }
    }
    Ok(out)
}

/// Validate a 14-digit GTIN check digit.
pub fn validate_gtin14(gtin: &str) -> bool {
    if gtin.len() != 14 || !gtin.bytes().all(|b| b.is_ascii_digit()) {
        return false;
    }
    let mut sum = 0u32;
    for (i, ch) in gtin[..13].bytes().rev().enumerate() {
        let digit = (ch - b'0') as u32;
        sum += if i % 2 == 0 { digit * 3 } else { digit };
    }
    let check = (10 - (sum % 10)) % 10;
    check == gtin.as_bytes()[13] as u32 - b'0' as u32
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn code39_full_ascii_expands_lowercase_and_symbols() {
        assert_eq!(code39_full_ascii("Zip").unwrap(), "Z+I+P");
        assert_eq!(code39_full_ascii("a!~").unwrap(), "+A/A%S");
        assert_eq!(code39_full_ascii("ABC-123").unwrap(), "ABC-123");
        assert!(!encode_1d("CODE39", "Zip").unwrap().is_empty());
    }

    #[test]
    fn upca_accepts_eleven_digit_payload_and_adds_check_digit() {
        let short = encode_1d("UPC-A", "12345678910").unwrap();
        let full = encode_1d("UPC-A", "123456789104").unwrap();
        assert_eq!(short, full);
    }
}
