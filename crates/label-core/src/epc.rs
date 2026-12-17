//! EPC Tag Data Standard encoders.
//!
//! Currently covers SGTIN-96 (96-bit serialized GTIN). The encoder accepts a
//! GTIN-14 plus the GS1 company prefix length so the partition can be chosen
//! deterministically, then packs header/filter/partition/company prefix/item
//! reference/serial into 96 bits.

/// Encoded SGTIN-96 tag data.
#[derive(Debug, Clone)]
pub struct Sgtin96 {
    pub hex: String,
    pub uri: String,
    pub partition: u8,
    pub item_reference: String,
}

/// Encode a GTIN-14 into SGTIN-96.
///
/// `company_prefix` must be the company prefix digits as they appear inside the
/// GTIN-14 (6..12 digits). `serial` must fit in 38 bits, `filter` in 3 bits.
pub fn encode_sgtin96(
    gtin14: &str,
    company_prefix: &str,
    serial: u64,
    filter: u8,
) -> Result<Sgtin96, String> {
    let digits: Vec<u8> = gtin14
        .chars()
        .map(|ch| ch.to_digit(10).map(|digit| digit as u8))
        .collect::<Option<Vec<_>>>()
        .ok_or_else(|| "GTIN-14 must contain only digits".to_string())?;
    if digits.len() != 14 {
        return Err("GTIN-14 must be exactly 14 digits".to_string());
    }
    let prefix: Vec<u8> = company_prefix
        .chars()
        .map(|ch| ch.to_digit(10).map(|digit| digit as u8))
        .collect::<Option<Vec<_>>>()
        .ok_or_else(|| "company prefix must contain only digits".to_string())?;
    if !(6..=12).contains(&prefix.len()) {
        return Err("company prefix length must be 6..12".to_string());
    }
    if digits[1..1 + prefix.len()] != prefix[..] {
        return Err("company prefix does not match the GTIN-14".to_string());
    }
    if !valid_check_digit(&digits) {
        return Err("GTIN-14 check digit is invalid".to_string());
    }
    if serial >= (1u64 << 38) {
        return Err("serial must fit in 38 bits".to_string());
    }
    if filter > 7 {
        return Err("filter must be 0..7".to_string());
    }

    let partition = 12 - prefix.len(); // 6-digit prefix -> partition 6
    const CP_BITS: [u32; 7] = [40, 37, 34, 30, 27, 24, 20];
    const IR_BITS: [u32; 7] = [4, 7, 10, 14, 17, 20, 24];
    let cp_bits = CP_BITS[partition];
    let ir_bits = IR_BITS[partition];
    let company: u64 = prefix
        .iter()
        .fold(0u64, |value, digit| value * 10 + u64::from(*digit));
    let item_reference = format!(
        "{}{}",
        digits[0],
        digits_to_string(&digits[1 + prefix.len()..13])
    );
    let item: u64 = item_reference.chars().fold(0u64, |value, ch| {
        value * 10 + ch.to_digit(10).unwrap_or(0) as u64
    });
    if company >= (1u64 << cp_bits) {
        return Err("company prefix does not fit the selected partition".to_string());
    }
    if item >= (1u64 << ir_bits) {
        return Err("item reference does not fit the selected partition".to_string());
    }

    let mut value: u128 = 0x30;
    push_bits(&mut value, 3, u128::from(filter));
    push_bits(&mut value, 3, u128::from(partition as u8));
    push_bits(&mut value, cp_bits, u128::from(company));
    push_bits(&mut value, ir_bits, u128::from(item));
    push_bits(&mut value, 38, u128::from(serial));

    let hex = format!("{value:024X}");
    let uri = format!("urn:epc:tag:sgtin-96:{filter}.{company_prefix}.{item_reference}.{serial}");
    Ok(Sgtin96 {
        hex,
        uri,
        partition: partition as u8,
        item_reference,
    })
}

fn push_bits(value: &mut u128, bits: u32, field: u128) {
    *value = (*value << bits) | (field & ((1u128 << bits) - 1));
}

fn digits_to_string(digits: &[u8]) -> String {
    digits
        .iter()
        .map(|digit| char::from(b'0' + digit))
        .collect()
}

fn valid_check_digit(digits: &[u8]) -> bool {
    if digits.len() != 14 {
        return false;
    }
    let mut sum = 0u32;
    for (index, digit) in digits[..13].iter().rev().enumerate() {
        let weight = if index % 2 == 0 { 3 } else { 1 };
        sum += u32::from(*digit) * weight;
    }
    let check = (10 - sum % 10) % 10;
    check == u32::from(digits[13])
}
