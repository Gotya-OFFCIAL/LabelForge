//! Placeholder and transform resolution for label text, barcodes and QR codes.
//!
//! Supported syntax inside `{...}`:
//!
//! - `{name}` — variable value (case-insensitive fallback)
//! - `{name|upper}`, `{name|lower}`, `{name|trim}`
//! - `{name|left:3}`, `{name|right:3}`, `{name|mid:2:3}` (1-based, VB `Mid` style)
//! - `{name|mod10}`, `{name|mod43}` — append a GS1 / Code 39 check digit
//! - `{DATE}` / `{DATE:yyyy-MM-dd}` — current local date
//! - `{DATE+1d:yyyy-MM-dd}` / `{DATE-2w:yyyy-MM-dd}` / `{DATE+3m:...}` / `{DATE+1y:...}`
//! - `{TIME}` / `{TIME:HH:mm:ss}` — current local time
//! - `{COUNTER}` / `{COUNTER:100}` / `{COUNTER:100:5}` — batch row counter
//!
//! Date patterns use Windows/BarTender style tokens (`yyyy`, `MM`, `dd`, `HH`,
//! `mm`, `ss`, `fff`, `tt`). A pattern containing `%` is passed to chrono
//! directly. Unknown placeholders are left untouched so a missing variable is
//! visible in the designer instead of silently disappearing.

use chrono::{DateTime, Duration, Local, Months};
use std::collections::HashMap;

/// Resolution context for one label page. `row` is zero-based, `now` is
/// captured once per render/batch so every row sees the same clock.
pub struct ResolveContext<'a> {
    pub values: &'a HashMap<String, String>,
    pub row: usize,
    pub now: DateTime<Local>,
}

impl<'a> ResolveContext<'a> {
    pub fn new(values: &'a HashMap<String, String>) -> Self {
        Self {
            values,
            row: 0,
            now: Local::now(),
        }
    }

    pub fn with_row(values: &'a HashMap<String, String>, row: usize) -> Self {
        Self {
            values,
            row,
            now: Local::now(),
        }
    }

    pub fn at(values: &'a HashMap<String, String>, row: usize, now: DateTime<Local>) -> Self {
        Self { values, row, now }
    }

    pub fn resolve(&self, text: &str) -> String {
        resolve_with(text, self)
    }
}

/// Snapshot of the local clock, useful for keeping a batch consistent.
pub fn local_now() -> DateTime<Local> {
    Local::now()
}

/// Convenience wrapper for callers that only have a variable map.
pub fn resolve_text(text: &str, values: &HashMap<String, String>) -> String {
    ResolveContext::new(values).resolve(text)
}

fn resolve_with(text: &str, ctx: &ResolveContext<'_>) -> String {
    if !text.contains('{') {
        return text.to_string();
    }
    let mut out = String::with_capacity(text.len());
    let mut rest = text;
    while let Some(start) = rest.find('{') {
        out.push_str(&rest[..start]);
        let after = &rest[start + 1..];
        let Some(end) = after.find('}') else {
            out.push_str(&rest[start..]);
            return out;
        };
        let inner = &after[..end];
        match resolve_placeholder(inner, ctx) {
            Some(value) => out.push_str(&value),
            None => {
                out.push('{');
                out.push_str(inner);
                out.push('}');
            }
        }
        rest = &after[end + 1..];
    }
    out.push_str(rest);
    out
}

fn resolve_placeholder(inner: &str, ctx: &ResolveContext<'_>) -> Option<String> {
    let inner = inner.trim();
    if inner.is_empty() {
        return None;
    }
    let mut parts = inner.split('|');
    let source = parts.next().unwrap_or_default().trim();
    let mut value = source_value(source, ctx)?;
    for transform in parts {
        value = apply_transform(&value, transform.trim())?;
    }
    Some(value)
}

fn source_value(source: &str, ctx: &ResolveContext<'_>) -> Option<String> {
    if let Some(value) = lookup(ctx.values, source) {
        return Some(value);
    }
    if let Some((body, format)) = split_date(source) {
        return date_value(body, format, ctx.now);
    }
    if let Some((body, format)) = split_time(source) {
        return time_value(body, format, ctx.now);
    }
    if source.len() >= 7 && source[..7].eq_ignore_ascii_case("COUNTER") {
        return counter_value(&source[7..], ctx.row);
    }
    None
}

fn lookup(values: &HashMap<String, String>, name: &str) -> Option<String> {
    if let Some(value) = values.get(name) {
        return Some(value.clone());
    }
    values
        .iter()
        .find(|(key, _)| key.eq_ignore_ascii_case(name))
        .map(|(_, value)| value.clone())
}

fn split_date(source: &str) -> Option<(&str, &str)> {
    let (body, format) = match source.split_once(':') {
        Some((body, format)) => (body, format),
        None => (source, "yyyy-MM-dd"),
    };
    if body.eq_ignore_ascii_case("DATE")
        || body.to_ascii_uppercase().starts_with("DATE+")
        || body.to_ascii_uppercase().starts_with("DATE-")
    {
        Some((body, format))
    } else {
        None
    }
}

fn split_time(source: &str) -> Option<(&str, &str)> {
    let (body, format) = match source.split_once(':') {
        Some((body, format)) => (body, format),
        None => (source, "HH:mm:ss"),
    };
    if body.eq_ignore_ascii_case("TIME") {
        Some((body, format))
    } else {
        None
    }
}

fn date_value(body: &str, format: &str, now: DateTime<Local>) -> Option<String> {
    let upper = body.to_ascii_uppercase();
    let base = &upper[..4];
    if !base.eq("DATE") {
        return None;
    }
    let offset = &body[4..];
    let adjusted = apply_offset(now, offset)?;
    Some(format_datetime(adjusted, format))
}

fn time_value(_body: &str, format: &str, now: DateTime<Local>) -> Option<String> {
    Some(format_datetime(now, format))
}

fn apply_offset(mut now: DateTime<Local>, offset: &str) -> Option<DateTime<Local>> {
    if offset.is_empty() {
        return Some(now);
    }
    let sign = if offset.starts_with('+') {
        1i32
    } else if offset.starts_with('-') {
        -1
    } else {
        return None;
    };
    let rest = &offset[1..];
    let unit = rest.chars().last()?.to_ascii_lowercase();
    let number = &rest[..rest.len() - 1];
    let amount: u64 = number.parse().ok()?;
    let amount = amount as i32 * sign;
    match unit {
        'd' => now = now.checked_add_signed(Duration::days(amount as i64))?,
        'w' => now = now.checked_add_signed(Duration::weeks(amount as i64))?,
        'm' => {
            let months = Months::new(amount.unsigned_abs());
            now = if amount >= 0 {
                now.checked_add_months(months)?
            } else {
                now.checked_sub_months(months)?
            };
        }
        'y' => {
            let months = Months::new(amount.unsigned_abs() * 12);
            now = if amount >= 0 {
                now.checked_add_months(months)?
            } else {
                now.checked_sub_months(months)?
            };
        }
        _ => return None,
    }
    Some(now)
}

fn counter_value(params: &str, row: usize) -> Option<String> {
    if !params.is_empty() && !params.starts_with(':') {
        return None;
    }
    let mut start = 1i64;
    let mut step = 1i64;
    let args: Vec<&str> = params.trim_start_matches(':').split(':').collect();
    if !params.is_empty() {
        start = args.first()?.parse().ok()?;
        if let Some(step_arg) = args.get(1) {
            step = step_arg.parse().ok()?;
        }
        if args.len() > 2 {
            return None;
        }
    }
    let value = start + row as i64 * step;
    Some(value.to_string())
}

fn apply_transform(value: &str, transform: &str) -> Option<String> {
    let lower = transform.to_ascii_lowercase();
    match lower.as_str() {
        "upper" => Some(value.to_uppercase()),
        "lower" => Some(value.to_lowercase()),
        "trim" => Some(value.trim().to_string()),
        "mod10" => append_mod10(value),
        "mod43" => append_mod43(value),
        _ => {
            let (name, arg) = match transform.split_once(':') {
                Some((name, arg)) => (name.to_ascii_lowercase(), Some(arg)),
                None => (lower, None),
            };
            let number =
                |text: Option<&str>| -> Option<usize> { text?.trim().parse::<usize>().ok() };
            match name.as_str() {
                "left" => {
                    let n = number(arg)?;
                    Some(value.chars().take(n).collect())
                }
                "right" => {
                    let n = number(arg)?;
                    let chars: Vec<char> = value.chars().collect();
                    let start = chars.len().saturating_sub(n);
                    Some(chars[start..].iter().collect())
                }
                "mid" => {
                    let (start, len) = arg?.split_once(':')?;
                    let start = start.trim().parse::<usize>().ok()?.saturating_sub(1);
                    let len = len.trim().parse::<usize>().ok()?;
                    Some(value.chars().skip(start).take(len).collect())
                }
                _ => None,
            }
        }
    }
}

fn append_mod10(value: &str) -> Option<String> {
    let digits: Vec<u32> = value
        .chars()
        .map(|ch| ch.to_digit(10))
        .collect::<Option<Vec<_>>>()?;
    if digits.is_empty() {
        return None;
    }
    let mut sum = 0u32;
    for (index, digit) in digits.iter().rev().enumerate() {
        sum += if index % 2 == 0 { digit * 3 } else { *digit };
    }
    let check = (10 - sum % 10) % 10;
    Some(format!("{value}{check}"))
}

fn append_mod43(value: &str) -> Option<String> {
    const ALPHABET: &str = "0123456789ABCDEFGHIJKLMNOPQRSTUVWXYZ-. $/+%";
    let upper = value.to_uppercase();
    let mut sum = 0usize;
    for ch in upper.chars() {
        sum += ALPHABET.chars().position(|c| c == ch)?;
    }
    let check = ALPHABET.chars().nth(sum % 43)?;
    Some(format!("{value}{check}"))
}

fn format_datetime(now: DateTime<Local>, pattern: &str) -> String {
    if pattern.contains('%') {
        return now.format(pattern).to_string();
    }
    now.format(&windows_pattern(pattern)).to_string()
}

/// Translate the most common BarTender/Windows date tokens into chrono's
/// strftime syntax. Longest tokens are matched first.
fn windows_pattern(pattern: &str) -> String {
    let chars: Vec<char> = pattern.chars().collect();
    let mut out = String::with_capacity(pattern.len() + 8);
    let mut i = 0;
    while i < chars.len() {
        let rest = &chars[i..];
        let matched = if rest.starts_with(&['y', 'y', 'y', 'y']) {
            "yyyy"
        } else if rest.starts_with(&['y', 'y']) {
            "yy"
        } else if rest.starts_with(&['M', 'M', 'M', 'M']) {
            "MMMM"
        } else if rest.starts_with(&['M', 'M', 'M']) {
            "MMM"
        } else if rest.starts_with(&['M', 'M']) {
            "MM"
        } else if rest.starts_with(&['d', 'd', 'd', 'd']) {
            "dddd"
        } else if rest.starts_with(&['d', 'd', 'd']) {
            "ddd"
        } else if rest.starts_with(&['d', 'd']) {
            "dd"
        } else if rest.starts_with(&['H', 'H']) {
            "HH"
        } else if rest.starts_with(&['h', 'h']) {
            "hh"
        } else if rest.starts_with(&['m', 'm']) {
            "mm"
        } else if rest.starts_with(&['s', 's']) {
            "ss"
        } else if rest.starts_with(&['f', 'f', 'f']) {
            "fff"
        } else if rest.starts_with(&['f', 'f']) {
            "ff"
        } else if rest.starts_with(&['t', 't']) {
            "tt"
        } else {
            match chars[i] {
                'M' => "M",
                'd' => "d",
                'H' => "H",
                'h' => "h",
                'm' => "m",
                's' => "s",
                'f' => "f",
                '%' => "%%",
                other => {
                    out.push(other);
                    i += 1;
                    continue;
                }
            }
        };
        let token = match matched {
            "yyyy" => "%Y",
            "yy" => "%y",
            "MMMM" => "%B",
            "MMM" => "%b",
            "MM" => "%m",
            "M" => "%-m",
            "dddd" => "%A",
            "ddd" => "%a",
            "dd" => "%d",
            "d" => "%-d",
            "HH" => "%H",
            "H" => "%-H",
            "hh" => "%I",
            "h" => "%-I",
            "mm" => "%M",
            "m" => "%-M",
            "ss" => "%S",
            "s" => "%-S",
            "fff" => "%.3f",
            "ff" => "%.2f",
            "f" => "%.9f",
            "tt" => "%p",
            _ => unreachable!(),
        };
        out.push_str(token);
        i += matched.chars().count();
    }
    out
}
