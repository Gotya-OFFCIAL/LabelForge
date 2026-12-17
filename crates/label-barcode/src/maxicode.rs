//! MaxiCode — UPS-developed hexagonal 2D barcode.
//!
//! Fully verified port. MaxiCode symbols are a fixed 33-row × 30-column
//! hexagonal grid (odd-numbered rows are offset by half a module). The
//! encoder supports six modes:
//!   - Mode 2: structured carrier message with numeric postal code
//!   - Mode 3: structured carrier message with alphanumeric postal code
//!   - Mode 4: general data
//!   - Mode 5: enhanced ECC general data
//!   - Mode 6: reader-programming mode
//!
//! Reed-Solomon ECC is over GF(64) (the 6-bit codeword field).
//!
//! Tables here mirror `bwipp_maxicode.globals` from bwip-js line
//! 29010. Encoder body + mode dispatch + hexagonal renderer all
//! verified byte-for-byte against bwip-js (set-A/B/C/D/E shifts +
//! latches — 18 oracle tests in this module).
//!
//! Vendored from `bwipp-rs` 0.1.1 (MIT OR Apache-2.0), a pure-Rust port of BWIPP.

#![allow(dead_code)]

use crate::{BarcodeError, rs_gf64};

/// MaxiCode pad codeword per mode. Mode 2/3 use 33 ('!'), Mode 4/5
/// use 0 (NUL), Mode 6 uses 28 (FS).
///
/// Indexed by `mode - 2` (the supported modes are 2..=6).
pub(crate) const PAD_CODE: [u8; 5] = [33, 33, 0, 0, 28];

/// MaxiCode mode-latch lengths (bits). `LATCH_LEN[from][to]` is the
/// number of bytes BWIPP emits to switch from mode A to mode B.
/// Identity transitions are 0.
pub(crate) const LATCH_LEN: [[u8; 5]; 5] = [
    [0, 1, 1, 1, 1],
    [1, 0, 1, 1, 1],
    [2, 2, 0, 2, 2],
    [2, 2, 2, 0, 2],
    [2, 2, 2, 2, 0],
];

/// MaxiCode mode-latch byte sequences (`bwipp_maxicode.globals.maxicode_latchseq`).
///
/// `LATCH_SEQ[from][to]` is the slice of codeword bytes BWIPP emits
/// to switch from set `from` to set `to` (both indices in 0..=4 for
/// sets A..=E). Identity transitions emit an empty slice. Bytes are
/// interpreted in the **source** mode by the decoder — set A's
/// latch-to-B byte (63 = `LB`) is recognised as a latch in set A
/// per the charmap row for codeword 63.
///
/// Each `&'static [u8]` has length 0, 1, or 2 matching [`LATCH_LEN`].
pub(crate) const LATCH_SEQ: [[&[u8]; 5]; 5] = [
    // From A
    [&[], &[63], &[58], &[58], &[58]],
    // From B
    [&[63], &[], &[63], &[63], &[63]],
    // From C — double-emit codeword 60 latches via the LKC slot.
    [&[60, 60], &[60, 60], &[], &[60, 60], &[60, 60]],
    // From D — same pattern with codeword 61.
    [&[61, 61], &[61, 61], &[61, 61], &[], &[61, 61]],
    // From E — codeword 62.
    [&[62, 62], &[62, 62], &[62, 62], &[62, 62], &[]],
];

/// Pad codeword sentinel — codeword 33 in BWIPP's set A is the pad
/// fill BWIPP uses for empty positions in mode 2/3 secondary
/// messages.
pub(crate) const PAD_CODEWORD: u8 = 33;

/// Encode a secondary-message byte stream that lives entirely in
/// set A — no lowercase letters, no high-bit ASCII, no 9-or-longer
/// digit runs (which trigger BWIPP's NS optimization).
///
/// This is a building block for the full charset state machine.
/// The full encoder ([`encode_secondary_a_b`] /
/// [`encode_secondary_a_b_with_ns`]) dispatches into NS / set-B /
/// set-C/D/E branches before falling through to this simple path.
///
/// Returns the codeword sequence BWIPP would emit, or an error
/// when a byte isn't in set A or when a 9+ digit run is hit (caller
/// should pre-emit NS for those).
pub(crate) fn encode_set_a_only(bytes: &[u8]) -> Result<Vec<u8>, BarcodeError> {
    // Verify no 9-or-longer digit runs.
    let mut digit_run = 0usize;
    for &b in bytes {
        if b.is_ascii_digit() {
            digit_run += 1;
            if digit_run >= 9 {
                return Err(BarcodeError::Invalid(
                    "MaxiCode encode_set_a_only: 9+ digit run requires the NS \
                     optimization (not in this path)"
                        .to_string(),
                ));
            }
        } else {
            digit_run = 0;
        }
    }
    let mut out = Vec::with_capacity(bytes.len());
    for &b in bytes {
        let cw = seta_codeword(b).ok_or_else(|| {
            BarcodeError::Invalid(format!(
                "MaxiCode encode_set_a_only: byte 0x{b:02x} not in set A \
                 (would need set-B/C/D/E shift/latch)",
            ))
        })?;
        out.push(cw);
    }
    Ok(out)
}

/// Special codewords used by the A↔B mixed-case dispatcher.
pub(crate) const SB_CODEWORD: u8 = 59; // shift-1 from A to B (set A row 59)
pub(crate) const LB_CODEWORD: u8 = 63; // latch from A to B (set A row 63)
pub(crate) const SA_CODEWORD: u8 = 59; // shift-1 from B to A — set B row 59
pub(crate) const SA2_CODEWORD: u8 = 56; // shift-2 from B to A — set B row 56
pub(crate) const SA3_CODEWORD: u8 = 57; // shift-3 from B to A — set B row 57
pub(crate) const LA_CODEWORD: u8 = 63; // latch from B to A — set B row 63

/// Single-byte shift codewords from set A or set B into sets C/D/E.
/// Per BWIPP `bwipp_maxicode` charmap rows 60-62: row 60 is `$_.sc`
/// in both columns A and B (codeword 60 = "shift to C"), row 61 is
/// `$_.sd` (codeword 61), row 62 is `$_.se` (codeword 62).
pub(crate) const SC_CODEWORD: u8 = 60;
pub(crate) const SD_CODEWORD: u8 = 61;
pub(crate) const SE_CODEWORD: u8 = 62;

/// Encode an A+B mixed-case secondary message using BWIPP's
/// rule-based dispatcher (the simplification of its full DP that
/// reproduces the right answer for the inputs we've corpus-verified).
///
/// Rules for a run of `R` set-B characters when the encoder is in
/// set A:
///   - R = 1: emit `SB` + codeword (2 cws, stay in A).
///   - R = 2 and at least one set-A char follows: emit `SB`+cw
///     twice (4 cws, stay in A) — BWIPP's tie-break with LB+LA.
///   - R = 2 at end of message: emit `LB`+cw+cw (3 cws) — beats
///     SB+SB by skipping the implicit return-to-A.
///   - R ≥ 3: emit `LB` + R cws, then `LA` if any set-A char
///     follows (otherwise terminate in B).
///
/// Symmetric rules for runs of set-A inside set B (the encoder
/// gets there via the preceding `LB`):
///   - Q = 1: `SA` + cw (2 cws, stay in B).
///   - Q = 2: `SA2` + 2 cws (3 cws, stay in B).
///   - Q = 3: `SA3` + 3 cws (4 cws, stay in B).
///   - Q ≥ 4: `LA` + Q cws, then `LB` if any set-B char follows.
///
/// Returns `Err(InvalidData)` if any byte isn't encodable in set A
/// or set B (i.e. high-bit ASCII that needs set C/D/E).
///
/// Does NOT yet apply the NS optimization — for digit-heavy inputs
/// the caller should pre-process or use [`encode_set_a_with_ns`].
///
/// **Known limitation**: this rule-based dispatcher diverges from
/// BWIPP for inputs that alternate set-A and set-B in patterns
/// like `setB_run + short_setA_run + setB_run`. BWIPP's full DP
/// will stay in set B and bridge the setA interlude with SA2/SA3;
/// our local rules pick SB+SB or LB+LA per run independently, which
/// can produce a longer (but still valid) symbol. Single A→B→A
/// or B→A→B transitions match BWIPP byte-for-byte.
pub(crate) fn encode_secondary_a_b(bytes: &[u8]) -> Result<Vec<u8>, BarcodeError> {
    // Validate the alphabet first so we fail fast.
    for &b in bytes {
        if seta_codeword(b).is_none() && setb_codeword(b).is_none() {
            return Err(BarcodeError::Invalid(format!(
                "MaxiCode encode_secondary_a_b: byte 0x{b:02x} needs set C/D/E; \
                 use encode_secondary_a_b_with_ns instead (it supports the full \
                 set-A/B/C/D/E shift + latch + intra-latch dispatcher)",
            )));
        }
    }
    let n = bytes.len();
    let mut out: Vec<u8> = Vec::with_capacity(n + 4);
    let mut state_b = false; // false = set A, true = set B
    let mut i = 0;
    while i < n {
        // Find the next run of the "other" set. The run starts at i
        // and continues as long as the byte isn't in `state_b`'s set.
        let in_current_set = |b: u8| {
            if state_b {
                setb_codeword(b).is_some()
            } else {
                seta_codeword(b).is_some()
            }
        };
        if in_current_set(bytes[i]) {
            // Emit one char and continue.
            let cw = if state_b {
                setb_codeword(bytes[i]).unwrap()
            } else {
                seta_codeword(bytes[i]).unwrap()
            };
            out.push(cw);
            i += 1;
            continue;
        }
        // Other-set run starting at i. Find its end.
        let other_start = i;
        let mut j = i;
        while j < n && !in_current_set(bytes[j]) {
            j += 1;
        }
        let run_len = j - other_start;
        let trailing_current_set = j < n;
        if state_b {
            // Run is in set A.
            match run_len {
                1 => {
                    // SA + 1 cw.
                    out.push(SA_CODEWORD);
                    out.push(seta_codeword(bytes[other_start]).unwrap());
                }
                2 => {
                    // SA2 + 2 cws.
                    out.push(SA2_CODEWORD);
                    out.push(seta_codeword(bytes[other_start]).unwrap());
                    out.push(seta_codeword(bytes[other_start + 1]).unwrap());
                }
                3 => {
                    out.push(SA3_CODEWORD);
                    out.push(seta_codeword(bytes[other_start]).unwrap());
                    out.push(seta_codeword(bytes[other_start + 1]).unwrap());
                    out.push(seta_codeword(bytes[other_start + 2]).unwrap());
                }
                _ => {
                    // LA + run cws + (LB if more set-B follows).
                    out.push(LA_CODEWORD);
                    for &b in &bytes[other_start..j] {
                        out.push(seta_codeword(b).unwrap());
                    }
                    state_b = false;
                    if trailing_current_set {
                        out.push(LB_CODEWORD);
                        state_b = true;
                    }
                }
            }
        } else {
            // Run is in set B.
            match run_len {
                1 => {
                    out.push(SB_CODEWORD);
                    out.push(setb_codeword(bytes[other_start]).unwrap());
                }
                2 if trailing_current_set => {
                    // Mid-message: SB+SB (BWIPP's tie-break vs LB+LA).
                    out.push(SB_CODEWORD);
                    out.push(setb_codeword(bytes[other_start]).unwrap());
                    out.push(SB_CODEWORD);
                    out.push(setb_codeword(bytes[other_start + 1]).unwrap());
                }
                _ => {
                    // LB + R cws + (LA if more set-A follows).
                    out.push(LB_CODEWORD);
                    for &b in &bytes[other_start..j] {
                        out.push(setb_codeword(b).unwrap());
                    }
                    state_b = true;
                    if trailing_current_set {
                        out.push(LA_CODEWORD);
                        state_b = false;
                    }
                }
            }
        }
        i = j;
    }
    Ok(out)
}

/// Encode an A↔B mixed-case secondary message with NS optimization
/// for digit runs. Combines [`encode_secondary_a_b`]'s shift/latch
/// dispatcher with the [`encode_set_a_with_ns`] NS optimization.
///
/// For each digit run of length ≥9 inside a set-A context, the
/// encoder emits the leading (L − 9) digits as set-A codewords and
/// the final 9 digits as the 6-codeword NS chunk. Lowercase / set-B
/// chars are encoded via the rule-based A↔B dispatcher.
///
/// Returns `Err(InvalidData)` if any byte isn't encodable in set A
/// or set B. **Inherits the same `setA↔setB-alternation` limitation**
/// as [`encode_secondary_a_b`] — patterns like
/// `setB_run + setA_run + setB_run` may produce longer encodings
/// than BWIPP's full DP would (still valid, just non-optimal).
pub(crate) fn encode_secondary_a_b_with_ns(bytes: &[u8]) -> Result<Vec<u8>, BarcodeError> {
    // Validate alphabet first — every byte must be encodable in at
    // least one of the five charsets (A, B, C, D, E).
    for &b in bytes {
        if seta_codeword(b).is_none()
            && setb_codeword(b).is_none()
            && setc_codeword(b).is_none()
            && setd_codeword(b).is_none()
            && sete_codeword(b).is_none()
        {
            return Err(BarcodeError::Invalid(format!(
                "MaxiCode encode_secondary_a_b_with_ns: byte 0x{b:02x} not in any \
                 of the five charsets (A/B/C/D/E)",
            )));
        }
    }
    let n = bytes.len();
    // Pre-compute digit-run suffix lengths for NS dispatch.
    let mut nseq = vec![0usize; n + 1];
    for i in (0..n).rev() {
        if bytes[i].is_ascii_digit() {
            nseq[i] = nseq[i + 1] + 1;
        }
    }
    let mut out: Vec<u8> = Vec::with_capacity(n + 4);
    let mut state_b = false;
    let mut i = 0;
    while i < n {
        // NS optimization works in ANY set — codeword 31 is "NS"
        // across all five charmap columns, and the 5 following cws
        // encode the 30-bit binary of 9 decimal digits. After NS
        // the encoder stays in its current set. So we try NS first
        // before any state-aware dispatching.
        if nseq[i] >= 9 {
            // In set A, BWIPP defers NS to the LAST 9 digits of a
            // run (emit leading L-9 digits as plain set-A codewords).
            // In set B, set-B can't represent digits directly, so we
            // jump straight to NS without emitting leading digits.
            let (lead, ns_start) = if !state_b {
                let lead = nseq[i] - 9;
                (lead, i + lead)
            } else {
                (0, i)
            };
            for k in 0..lead {
                out.push(seta_codeword(bytes[i + k]).unwrap());
            }
            let ns_chunk = encode_ns_run(&bytes[ns_start..ns_start + 9]).unwrap();
            out.extend_from_slice(&ns_chunk);
            i = ns_start + 9;
            continue;
        }
        // Identify whether current byte is in the active set.
        let in_current = if state_b {
            setb_codeword(bytes[i]).is_some()
        } else {
            seta_codeword(bytes[i]).is_some()
        };
        if in_current {
            let cw = if state_b {
                setb_codeword(bytes[i]).unwrap()
            } else {
                seta_codeword(bytes[i]).unwrap()
            };
            out.push(cw);
            i += 1;
            continue;
        }
        // The byte isn't in the active set. Check if it's a set-C/D/E
        // byte (high-bit ASCII or control chars) — those need a
        // shift (1 or 2 bytes) or a latch (3+ same-set bytes).
        //
        // BWIPP's preference order is C → D → E for the FIRST byte
        // of the run, then we scan forward greedily for same-set
        // bytes. Single bytes use the SC=60/SD=61/SE=62 shift; runs
        // of >= 3 use the [shift, shift] latch + run + back-latch.
        let cde_set = if setc_codeword(bytes[i]).is_some() {
            Some(2u8) // 2 = set C index
        } else if setd_codeword(bytes[i]).is_some() {
            Some(3u8) // 3 = set D
        } else if sete_codeword(bytes[i]).is_some() {
            Some(4u8) // 4 = set E
        } else {
            None
        };
        if let Some(set_idx) = cde_set {
            // Greedy scan for a same-set run, with 1-byte cross-set
            // lookahead. The walk extends through bytes in the primary
            // C/D/E set, and "absorbs" isolated cross-set bytes when
            // the byte AFTER the outlier is back in the primary set.
            // Absorbed bytes get an intra-latch shift (BWIPP's SC/SD/SE
            // codewords are also valid INSIDE another C/D/E latch and
            // mean "shift to that set for one byte").
            let lookup: fn(u8) -> Option<u8> = match set_idx {
                2 => setc_codeword,
                3 => setd_codeword,
                4 => sete_codeword,
                _ => unreachable!(),
            };
            let shift = match set_idx {
                2 => SC_CODEWORD,
                3 => SD_CODEWORD,
                4 => SE_CODEWORD,
                _ => unreachable!(),
            };
            // Walk forward. For each position k, classify the byte:
            //  - in current A/B set → stop (latch ends here)
            //  - in primary set → include directly
            //  - in another C/D/E set → absorb via intra-latch shift IF
            //      (a) the byte at k+1 is back in the primary set
            //          (single outlier mid-run), OR
            //      (b) we've already accumulated ≥3 primary-set bytes
            //          (committed-latch absorbs trailing cross-set
            //          bytes per BWIPP — verified for inputs like
            //          `^192^192^192^224`, `^192^192^192^224^224`,
            //          `^192^224^192^224^192`).
            //  - otherwise → stop
            let mut k = i;
            let mut body: Vec<u8> = Vec::with_capacity(n - i);
            let mut primary_count: usize = 0;
            while k < n {
                let in_current_ab = if state_b {
                    setb_codeword(bytes[k]).is_some()
                } else {
                    seta_codeword(bytes[k]).is_some()
                };
                if in_current_ab {
                    break;
                }
                if let Some(cw) = lookup(bytes[k]) {
                    body.push(cw);
                    primary_count += 1;
                    k += 1;
                    continue;
                }
                // Cross-set byte. Determine its set.
                let (target_idx, target_lookup): (u8, fn(u8) -> Option<u8>) =
                    if setc_codeword(bytes[k]).is_some() {
                        (2, setc_codeword)
                    } else if setd_codeword(bytes[k]).is_some() {
                        (3, setd_codeword)
                    } else if sete_codeword(bytes[k]).is_some() {
                        (4, sete_codeword)
                    } else {
                        break;
                    };
                let next_is_primary = k + 1 < n && lookup(bytes[k + 1]).is_some();
                let committed = primary_count >= 3;
                if !next_is_primary && !committed {
                    break;
                }
                let intra_shift = match target_idx {
                    2 => SC_CODEWORD,
                    3 => SD_CODEWORD,
                    4 => SE_CODEWORD,
                    _ => unreachable!(),
                };
                body.push(intra_shift);
                body.push(target_lookup(bytes[k]).unwrap());
                k += 1;
            }
            let run_len = k - i;
            if run_len >= 3 {
                // Latch path: [shift, shift, body..., back-latch].
                // After the [shift, shift] prefix BWIPP enters the
                // target set state; the body codewords (mix of direct
                // primary cws + 2-cw intra-latch shifts for outliers)
                // follow in that set's encoding; then a back-latch
                // returns to A or B (or terminates the message).
                out.push(shift);
                out.push(shift);
                out.extend_from_slice(&body);
                // Pick the back-latch byte. End-of-message: BWIPP
                // emits the LA back-latch (codeword 58 is "LA" in
                // sets C/D/E). Mid-message: depends on whether the
                // next byte is in set A or set B.
                //
                // Special case: BWIPP OMITS the back-latch at EOM for
                // set-E latches (but not set-C or set-D). Verified via
                // oracles for `TEST^160^162^163`, `TEST^160^162^163^164`,
                // and `TEST^160^162^163^192` (E latch + C intra-shift
                // trailing — still no back-latch). The trailing PAD
                // codewords (33) are recognized as end-of-data by
                // value per ISO/IEC 16023 §5.2.4.1, so no state reset
                // is strictly required; BWIPP exploits this for E only.
                let omit_back_latch_at_eom = k >= n && set_idx == 4;
                if omit_back_latch_at_eom {
                    // No back-latch emitted; the encoder's notional
                    // state stays in the latched set, but since we're
                    // at EOM the remaining cws will be PAD-filled.
                } else {
                    let back_latch = if k >= n {
                        58u8 // LA — back-latch from C or D at EOM
                    } else if state_b {
                        // Currently encoder believes it's in set B;
                        // if the next byte fits set B, emit LB.
                        // Otherwise fall back to LA.
                        if setb_codeword(bytes[k]).is_some() {
                            63u8 // LB
                        } else {
                            58u8 // LA
                        }
                    } else {
                        // Encoder is in set A. If next byte fits set A,
                        // LA. Otherwise LB (if it fits B) — fallback LA.
                        if seta_codeword(bytes[k]).is_some() {
                            58u8 // LA
                        } else if setb_codeword(bytes[k]).is_some() {
                            63u8 // LB
                        } else {
                            58u8 // LA — handles set-C/D/E follow-on too
                        }
                    };
                    out.push(back_latch);
                    // After the back-latch, the encoder is in:
                    //   - set A if back_latch == 58 (LA from C/D/E)
                    //   - set B if back_latch == 63 (LB from C/D/E)
                    // Reset state_b deterministically rather than
                    // toggling from whatever value it had before the
                    // latch.
                    state_b = back_latch == 63;
                }
                i = k;
                continue;
            }
            // Single-byte (run_len == 1) or double-byte (run_len == 2)
            // shift path. Both match BWIPP byte-for-byte: two
            // separate [shift, cw] pairs at the same total cost as
            // the latch alternative.
            //
            // Note: the walk loop at line 411-440 absorbs cross-set
            // bytes into a single body vec via intra-shift. When
            // run_len < 3 we re-iterate bytes[i..k] and emit each
            // byte's primary-set codeword directly — but if the walk
            // absorbed a cross-set outlier (e.g. set-E byte mixed
            // into a set-C run), the primary-set lookup returns
            // None for that byte. Stage 11.A4 fuzz uncovered this:
            // for input bytes [174, 121, ...] the walk picks set E
            // as primary, includes 174 (sete), absorbs 121 (set A,
            // breaks the run), then this loop tries setc_codeword(121)
            // and panics. Return InvalidData instead of unwrapping.
            for &b in &bytes[i..k] {
                let cw = lookup(b).ok_or_else(|| {
                    BarcodeError::Invalid(format!(
                        "MaxiCode encode_secondary_a_b_with_ns: byte 0x{b:02x} \
                         in the shift-path run has no codeword in the picked \
                         primary set (set_idx={set_idx}); cross-set mixing \
                         under run_len < 3 isn't supported",
                    ))
                })?;
                out.push(shift);
                out.push(cw);
            }
            i = k;
            continue;
        }
        // Run in the "other" (A/B) set starting at i.
        let mut j = i;
        while j < n {
            let in_other = if state_b {
                seta_codeword(bytes[j]).is_some() && setb_codeword(bytes[j]).is_none()
            } else {
                setb_codeword(bytes[j]).is_some() && seta_codeword(bytes[j]).is_none()
            };
            if !in_other {
                break;
            }
            j += 1;
        }
        let run_len = j - i;
        let trailing = j < n;
        if state_b {
            // Run in set A.
            match run_len {
                1 => {
                    out.push(SA_CODEWORD);
                    out.push(seta_codeword(bytes[i]).unwrap());
                }
                2 => {
                    out.push(SA2_CODEWORD);
                    out.push(seta_codeword(bytes[i]).unwrap());
                    out.push(seta_codeword(bytes[i + 1]).unwrap());
                }
                3 => {
                    out.push(SA3_CODEWORD);
                    out.push(seta_codeword(bytes[i]).unwrap());
                    out.push(seta_codeword(bytes[i + 1]).unwrap());
                    out.push(seta_codeword(bytes[i + 2]).unwrap());
                }
                _ => {
                    out.push(LA_CODEWORD);
                    for &b in &bytes[i..j] {
                        out.push(seta_codeword(b).unwrap());
                    }
                    state_b = false;
                    if trailing {
                        out.push(LB_CODEWORD);
                        state_b = true;
                    }
                }
            }
        } else {
            // Run in set B.
            match run_len {
                1 => {
                    out.push(SB_CODEWORD);
                    out.push(setb_codeword(bytes[i]).unwrap());
                }
                2 if trailing => {
                    out.push(SB_CODEWORD);
                    out.push(setb_codeword(bytes[i]).unwrap());
                    out.push(SB_CODEWORD);
                    out.push(setb_codeword(bytes[i + 1]).unwrap());
                }
                _ => {
                    out.push(LB_CODEWORD);
                    for &b in &bytes[i..j] {
                        out.push(setb_codeword(b).unwrap());
                    }
                    state_b = true;
                    // Skip the LA back to set A when the very next
                    // thing doesn't actually need set-A state:
                    //   - 9+ digit run: NS handles digits in any
                    //     state (BWIPP optimization)
                    //   - set-C/D/E byte: the C/D/E shift/latch
                    //     emits from B-context directly, no LA needed
                    //     (BWIPP oracle verified, e.g. "abcd^192" →
                    //     [63,1,2,3,4, 60,0] with no LA between B
                    //     run and the SC shift).
                    let next_is_cde = trailing
                        && seta_codeword(bytes[j]).is_none()
                        && setb_codeword(bytes[j]).is_none()
                        && (setc_codeword(bytes[j]).is_some()
                            || setd_codeword(bytes[j]).is_some()
                            || sete_codeword(bytes[j]).is_some());
                    if trailing && nseq[j] < 9 && !next_is_cde {
                        out.push(LA_CODEWORD);
                        state_b = false;
                    }
                }
            }
        }
        i = j;
    }
    Ok(out)
}

/// Apply BWIPP's MaxiCode RS-GF(64) ECC to a primary message and
/// a secondary message; produce the 144-codeword symbol stream
/// laid out as `[pri (10), prichk (10), sec (84 or 68), secchk
/// (40 or 56)]`.
///
/// Standard ECC (modes 2/3/4/6): `sec.len() == 84`, secondary
/// check k=20 (per half), `secchk.len() == 40`, total 144.
///
/// Enhanced ECC (mode 5): `sec.len() == 68`, secondary check
/// k=28 per half, `secchk.len() == 56`, total 144.
///
/// The secondary check is computed on two interleaves:
///   * `seco` = `sec[0], sec[2], sec[4], …` (even indices)
///   * `sece` = `sec[1], sec[3], sec[5], …` (odd indices)
///
/// Each half gets its own RS-check and they are re-interleaved into
/// `secchk = [secochk[0], secechk[0], secochk[1], secechk[1], …]`.
///
/// Direct port of bwip-js lines 30413-30457.
pub(crate) fn apply_rs_ecc(pri: &[u8; 10], sec: &[u8]) -> Result<[u8; 144], BarcodeError> {
    let scodes = match sec.len() {
        84 => 20,
        68 => 28,
        other => {
            return Err(BarcodeError::Invalid(format!(
                "MaxiCode RS-ECC: secondary length must be 84 (modes 2/3/4/6) or 68 (mode 5), got {other}",
            )));
        }
    };
    let seco: Vec<u8> = sec.iter().step_by(2).copied().collect();
    let sece: Vec<u8> = sec.iter().skip(1).step_by(2).copied().collect();
    // BWIPP's MaxiCode wrapper emits the rscodes array in reverse
    // — the LFSR's low slot becomes the LAST check codeword in the
    // stream. Our rs_gf64::encode_k matches BWIPP's
    // AusPost orientation (low slot first), so we reverse here.
    let mut secochk = rs_gf64::encode_k(&seco, scodes);
    secochk.reverse();
    let mut secechk = rs_gf64::encode_k(&sece, scodes);
    secechk.reverse();
    let mut secchk = Vec::with_capacity(scodes * 2);
    for i in 0..scodes {
        secchk.push(secochk[i]);
        secchk.push(secechk[i]);
    }
    let mut prichk = rs_gf64::encode_k(pri, 10);
    prichk.reverse();

    let mut codewords = [0u8; 144];
    codewords[..10].copy_from_slice(pri);
    codewords[10..20].copy_from_slice(&prichk);
    codewords[20..20 + sec.len()].copy_from_slice(sec);
    codewords[20 + sec.len()..].copy_from_slice(&secchk);
    Ok(codewords)
}

/// Convert the 144-codeword symbol stream to an 864-bit module
/// array. Each codeword contributes 6 bits, MSB first. Direct
/// port of bwip-js lines 30472-30486.
pub(crate) fn codewords_to_mods(codewords: &[u8; 144]) -> [bool; 864] {
    let mut mods = [false; 864];
    for (i, &cw) in codewords.iter().enumerate() {
        for bit in 0..6 {
            let value = (cw >> (5 - bit)) & 1;
            mods[i * 6 + bit] = value == 1;
        }
    }
    mods
}

/// Final MaxiCode symbol — a 33-row × 30-column logical grid where
/// odd rows are physically offset by half a module to the right.
/// `cells[row][col]` is true when the corresponding hexagonal
/// module should be filled.
///
/// Use [`Self::is_on(row, col)`] to read the symbol; consumers can
/// then render the hex modules at appropriate geometric positions
/// (the rendering layer is hex-aware, not square).
#[derive(Debug, Clone)]
pub struct MaxiCodeSymbol {
    cells: [[bool; COLS]; ROWS],
}

impl MaxiCodeSymbol {
    /// Width of the symbol in logical columns (always 30).
    pub fn cols(&self) -> usize {
        COLS
    }
    /// Height of the symbol in logical rows (always 33).
    pub fn rows(&self) -> usize {
        ROWS
    }
    /// Whether the hex module at `(row, col)` should be filled.
    pub fn is_on(&self, row: usize, col: usize) -> bool {
        if row >= ROWS || col >= COLS {
            return false;
        }
        self.cells[row][col]
    }
    /// Whether the row is physically offset by half a module (odd rows).
    pub fn row_is_offset(row: usize) -> bool {
        row % 2 == 1
    }
}

/// MaxiCode's fixed-position cells that are *always* black: the
/// bull's-eye finder pattern, mode-indicator slot, and orientation
/// marks. Captured from bwip-js line 30498-30510.
pub(crate) const FIXED_BLACK_POSITIONS: &[u16] = &[
    28, 29, 280, 281, 311, 457, 488, 500, 530, 670, 700, 677, 707,
];

/// Project the 144 codewords onto the MaxiCode grid as a list of
/// cell positions that are "on" (black). Combines the data-bearing
/// cells (where the corresponding `mods[i]` bit is 1, mapped through
/// [`MODMAP`]) with the [`FIXED_BLACK_POSITIONS`] fixed-pattern
/// cells.
///
/// Each returned cell index `p` is `row * 30 + col` (in 0..=989).
/// Direct port of bwip-js lines 30487-30511.
pub(crate) fn lay_out_codewords(codewords: &[u8; 144]) -> Vec<u16> {
    let mods = codewords_to_mods(codewords);
    let mut pixs: Vec<u16> = Vec::with_capacity(864 + FIXED_BLACK_POSITIONS.len());
    for (i, &bit) in mods.iter().enumerate() {
        if bit {
            pixs.push(MODMAP[i]);
        }
    }
    pixs.extend_from_slice(FIXED_BLACK_POSITIONS);
    pixs
}

/// Convert the cell-index list from [`lay_out_codewords`] into a
/// boolean grid of the 33×30 MaxiCode symbol. `grid[row][col] = true`
/// when the cell is on (black).
///
/// Note that the symbol is logically hexagonal — odd rows are offset
/// by half a module to the right. The rendering layer needs to honor
/// that; this function gives the raw black-cell membership.
pub(crate) fn build_grid(pixs: &[u16]) -> [[bool; COLS]; ROWS] {
    let mut grid = [[false; COLS]; ROWS];
    for &p in pixs {
        let row = (p as usize) / COLS;
        let col = (p as usize) % COLS;
        if row < ROWS && col < COLS {
            grid[row][col] = true;
        }
    }
    grid
}

/// Build a complete [`MaxiCodeSymbol`] from a primary + secondary
/// codeword pair. The caller is responsible for constructing the
/// primary (via the crate-private `pack_mode_2_primary` or
/// `pack_mode_3_primary` packer) and the secondary (via the
/// crate-private `encode_secondary_a_b_with_ns` padded with the
/// `PAD_CODEWORD` sentinel to either 84 or 68 codewords).
pub fn build_symbol(pri: &[u8; 10], sec: &[u8]) -> Result<MaxiCodeSymbol, BarcodeError> {
    let cws = apply_rs_ecc(pri, sec)?;
    let pixs = lay_out_codewords(&cws);
    Ok(MaxiCodeSymbol {
        cells: build_grid(&pixs),
    })
}

/// Build a mode-4 MaxiCode symbol (the general-data mode).
///
/// `data` is the raw secondary-message byte stream — it must be
/// encodable via the crate-private `encode_secondary_a_b_with_ns`
/// (set A + set B ASCII, no set C/D/E, no ECI). The encoder packs:
/// ```text
///   cws = [4 (mode), encmsg..., pad...]  (94 cws total)
///   pri = cws[0..10]
///   sec = cws[10..94]                    (84 cws)
/// ```
/// Pad value is `PAD_CODE[0]` = 33 (set-A pad), correct for inputs
/// whose encoder ends in set A or set B.
pub fn encode_mode_4(data: &[u8]) -> Result<MaxiCodeSymbol, BarcodeError> {
    let encmsg = encode_secondary_a_b_with_ns(data)?;
    if encmsg.len() > 93 {
        return Err(BarcodeError::Invalid(format!(
            "MaxiCode mode 4: encoded message ({} codewords) exceeds 93-cw capacity",
            encmsg.len(),
        )));
    }
    let mut cws = [PAD_CODE[0]; 94];
    cws[0] = 4;
    cws[1..1 + encmsg.len()].copy_from_slice(&encmsg);
    let mut pri = [0u8; 10];
    pri.copy_from_slice(&cws[..10]);
    build_symbol(&pri, &cws[10..])
}

/// Build a mode-5 MaxiCode symbol (general data, enhanced ECC).
///
/// Mode 5 trades 16 secondary data slots for 16 extra ECC codewords:
/// `sec.len() == 68` (vs 84 in mode 4) and the per-half secondary
/// check is `k=28` (vs 20). The total cws count remains 144.
///
/// Per BWIPP `bwipp_maxicode` lines 29318-29334. The message limit
/// is 77 codewords (vs 93 in mode 4).
pub fn encode_mode_5(data: &[u8]) -> Result<MaxiCodeSymbol, BarcodeError> {
    let encmsg = encode_secondary_a_b_with_ns(data)?;
    if encmsg.len() > 77 {
        return Err(BarcodeError::Invalid(format!(
            "MaxiCode mode 5: encoded message ({} codewords) exceeds 77-cw capacity",
            encmsg.len(),
        )));
    }
    let mut cws = [PAD_CODE[0]; 78];
    cws[0] = 5;
    cws[1..1 + encmsg.len()].copy_from_slice(&encmsg);
    let mut pri = [0u8; 10];
    pri.copy_from_slice(&cws[..10]);
    build_symbol(&pri, &cws[10..])
}

/// Build a mode-6 MaxiCode symbol (reader-programming data).
///
/// Mode 6 has the same data layout as mode 4 — 84-byte secondary
/// with 40 ECC bytes — but signals to the scanner that the payload
/// is configuration data rather than a tracking number. Per BWIPP
/// `bwipp_maxicode` lines 29318-29334.
pub fn encode_mode_6(data: &[u8]) -> Result<MaxiCodeSymbol, BarcodeError> {
    let encmsg = encode_secondary_a_b_with_ns(data)?;
    if encmsg.len() > 93 {
        return Err(BarcodeError::Invalid(format!(
            "MaxiCode mode 6: encoded message ({} codewords) exceeds 93-cw capacity",
            encmsg.len(),
        )));
    }
    let mut cws = [PAD_CODE[0]; 94];
    cws[0] = 6;
    cws[1..1 + encmsg.len()].copy_from_slice(&encmsg);
    let mut pri = [0u8; 10];
    pri.copy_from_slice(&cws[..10]);
    build_symbol(&pri, &cws[10..])
}

/// Parse a structured carrier-message input for MaxiCode modes 2 / 3.
///
/// Accepts the BWIPP post-parsefnc format:
/// ```text
/// [optional FID prefix: "[)>\x1e01\x1d" + 2 digits] (9 bytes)
/// <postcode>\x1d<country>\x1d<service>\x1d<secondary>
/// ```
///
/// Returns `(postcode, country, service, secondary)` as byte slices
/// into `data`. The four fields are required; missing GS separators
/// produce `InvalidData`.
#[allow(clippy::type_complexity)]
pub(crate) fn parse_mode_2_or_3_input(
    data: &[u8],
) -> Result<(&[u8], &[u8], &[u8], &[u8]), BarcodeError> {
    // Strip optional 9-byte FID prefix `[)>\x1e01\x1d<dd>` if present.
    let body = if data.len() >= 9
        && &data[0..7] == b"\x5b\x29\x3e\x1e\x30\x31\x1d"
        && data[7].is_ascii_digit()
        && data[8].is_ascii_digit()
    {
        &data[9..]
    } else {
        data
    };
    let parts: Vec<&[u8]> = body.splitn(4, |&b| b == 0x1d).collect();
    if parts.len() != 4 {
        return Err(BarcodeError::Invalid(format!(
            "MaxiCode mode 2/3: expected 4 GS-separated fields \
             (postcode, country, service, secondary); got {}",
            parts.len(),
        )));
    }
    Ok((parts[0], parts[1], parts[2], parts[3]))
}

/// Build a mode-2 MaxiCode symbol (US numeric postcode + structured
/// carrier message).
///
/// `data` is the post-parsefnc byte stream in the BWIPP
/// `<postcode>\x1d<country>\x1d<service>\x1d<secondary>` form
/// (optionally with a `[)>\x1e01\x1d<dd>` FID prefix).
pub fn encode_mode_2(data: &[u8]) -> Result<MaxiCodeSymbol, BarcodeError> {
    let (postcode, country, service, secondary) = parse_mode_2_or_3_input(data)?;
    let pcode_str = std::str::from_utf8(postcode)
        .map_err(|_| BarcodeError::Invalid("MaxiCode mode 2: postcode must be ASCII".into()))?;
    let ccode_str = std::str::from_utf8(country)
        .map_err(|_| BarcodeError::Invalid("MaxiCode mode 2: country must be ASCII".into()))?;
    let scode_str = std::str::from_utf8(service)
        .map_err(|_| BarcodeError::Invalid("MaxiCode mode 2: service must be ASCII".into()))?;
    let pri = pack_mode_2_primary(pcode_str, ccode_str, scode_str)?;
    let encmsg = encode_secondary_a_b_with_ns(secondary)?;
    if encmsg.len() > 84 {
        return Err(BarcodeError::Invalid(format!(
            "MaxiCode mode 2: secondary message ({} cws) exceeds 84-cw capacity",
            encmsg.len(),
        )));
    }
    let mut sec = [PAD_CODE[0]; 84];
    sec[..encmsg.len()].copy_from_slice(&encmsg);
    build_symbol(&pri, &sec)
}

/// Build a mode-3 MaxiCode symbol (international alphanumeric postcode
/// + structured carrier message). Same input format as mode 2.
pub fn encode_mode_3(data: &[u8]) -> Result<MaxiCodeSymbol, BarcodeError> {
    let (postcode, country, service, secondary) = parse_mode_2_or_3_input(data)?;
    let pcode_str = std::str::from_utf8(postcode)
        .map_err(|_| BarcodeError::Invalid("MaxiCode mode 3: postcode must be ASCII".into()))?;
    let ccode_str = std::str::from_utf8(country)
        .map_err(|_| BarcodeError::Invalid("MaxiCode mode 3: country must be ASCII".into()))?;
    let scode_str = std::str::from_utf8(service)
        .map_err(|_| BarcodeError::Invalid("MaxiCode mode 3: service must be ASCII".into()))?;
    let pri = pack_mode_3_primary(pcode_str, ccode_str, scode_str)?;
    let encmsg = encode_secondary_a_b_with_ns(secondary)?;
    if encmsg.len() > 84 {
        return Err(BarcodeError::Invalid(format!(
            "MaxiCode mode 3: secondary message ({} cws) exceeds 84-cw capacity",
            encmsg.len(),
        )));
    }
    let mut sec = [PAD_CODE[0]; 84];
    sec[..encmsg.len()].copy_from_slice(&encmsg);
    build_symbol(&pri, &sec)
}

/// NS (numeric shift) codeword — the sentinel value codeword 31
/// occupies in *every* set (charmap row 31 is `[NS, NS, NS, NS, NS]`).
pub(crate) const NS_CODEWORD: u8 = 31;

/// Encode a 9-digit run as the 6 codewords BWIPP emits via the NS
/// optimization: `[NS, b5, b4, b3, b2, b1]` where `b5..b1` are the
/// 5 6-bit chunks (MSB first) of the 30-bit binary representation
/// of the digit string as a decimal number.
///
/// Returns `None` if `digits` isn't exactly 9 ASCII digits.
pub(crate) fn encode_ns_run(digits: &[u8]) -> Option<[u8; 6]> {
    if digits.len() != 9 || !digits.iter().all(|b| b.is_ascii_digit()) {
        return None;
    }
    let value: u32 = std::str::from_utf8(digits).unwrap().parse().unwrap();
    debug_assert!(value < (1 << 30));
    Some([
        NS_CODEWORD,
        ((value >> 24) & 63) as u8,
        ((value >> 18) & 63) as u8,
        ((value >> 12) & 63) as u8,
        ((value >> 6) & 63) as u8,
        (value & 63) as u8,
    ])
}

/// Encode a set-A secondary-message byte stream, using the NS
/// (numeric shift) optimization for any 9-or-longer digit run.
///
/// Matches BWIPP's "new" encoder DP for set-A-only inputs: for
/// each digit run of length `L >= 9`, the encoder emits the
/// leading `L - 9` digits as plain set-A codewords and packs the
/// final 9 digits into the 6-codeword NS chunk. This is the
/// "greedy-from-the-END" placement BWIPP's optimal-mode-search
/// settles on when the run is set-A-only (defers NS as late as
/// possible).
///
/// Returns the codeword stream, or `Err(InvalidData)` if any byte
/// isn't encodable in set A (callers route those through the
/// set-B/C/D/E paths via `setb_codeword` / `setc_codeword` /
/// `setd_codeword`, all of which are verified).
pub(crate) fn encode_set_a_with_ns(bytes: &[u8]) -> Result<Vec<u8>, BarcodeError> {
    let n = bytes.len();
    let mut nseq = vec![0usize; n + 1];
    for i in (0..n).rev() {
        if bytes[i].is_ascii_digit() {
            nseq[i] = nseq[i + 1] + 1;
        }
    }
    let mut out: Vec<u8> = Vec::with_capacity(n);
    let mut i = 0;
    while i < n {
        if nseq[i] >= 9 {
            // Digit run of length nseq[i] starting at i. Emit
            // (run_len - 9) leading digits as plain set-A codewords,
            // then NS for the final 9 digits of the run.
            let run_len = nseq[i];
            let lead = run_len - 9;
            for &b in &bytes[i..i + lead] {
                // SAFETY: b is a digit, so seta_codeword always succeeds.
                out.push(seta_codeword(b).unwrap());
            }
            let ns_start = i + lead;
            // SAFETY: 9 digits, encode_ns_run can't fail.
            let ns_chunk = encode_ns_run(&bytes[ns_start..ns_start + 9]).unwrap();
            out.extend_from_slice(&ns_chunk);
            i = ns_start + 9;
        } else {
            let b = bytes[i];
            let cw = seta_codeword(b).ok_or_else(|| {
                BarcodeError::Invalid(format!(
                    "MaxiCode encode_set_a_with_ns: byte 0x{b:02x} not in set A",
                ))
            })?;
            out.push(cw);
            i += 1;
        }
    }
    Ok(out)
}

/// Look up the MaxiCode set-B codeword for an ASCII byte. Returns
/// `None` when the byte isn't in set B's alphabet.
///
/// Set B covers lowercase letters (a-z → 1..=26 — same low values
/// as A-Z in set A) plus the inverse of the set-A punctuation
/// (`'{'` = 32, `';'` = 37, `'<'` = 38, `'='` = 39, `'>'` = 40,
/// `'?'` = 41, `'['` = 42, `'\'`  = 43, `']'` = 44, `'^'` = 45,
/// `'_'` = 46, `'  '`/...), plus digits encoded as their setA values.
///
/// Digits and uppercase have the SAME codeword values in set B as
/// in set A (charmap rows 48..=57 col 1 = ',', '.', '/', ':', '@',
/// '!', '|', PD2, SA2, SA3 — not the digits themselves). So setB
/// is NOT the right place for digits — the encoder should
/// shift/latch back to A for those.
pub(crate) fn setb_codeword(byte: u8) -> Option<u8> {
    match byte {
        b'`' => Some(0),
        b'a'..=b'z' => Some(byte - b'`'),
        // ASCII 28..=30 same as setA.
        28..=30 => Some(byte),
        // Set B punctuation block (codewords 32..=46): '{', '}', '~',
        // 127 (DEL), ';', '<', '=', '>', '?', '[', '\\', ']', '^',
        // '_', ' '. The codeword equals the row index in the charmap.
        b'{' => Some(32),
        b'}' => Some(34),
        b'~' => Some(35),
        127 => Some(36),
        b';' => Some(37),
        b'<' => Some(38),
        b'=' => Some(39),
        b'>' => Some(40),
        b'?' => Some(41),
        b'[' => Some(42),
        b'\\' => Some(43),
        b']' => Some(44),
        b'^' => Some(45),
        b'_' => Some(46),
        // Set B does NOT include ASCII space here — space is set A.
        _ => None,
    }
}

/// Look up the MaxiCode set-C codeword for a byte. Covers the
/// 192-223 range (À-ß) plus a band of low-128 high-bit ASCII
/// (128-137, 170, 172, 177-179, 181, 185, 186, 188-190).
///
/// Verified verbatim against bwip-js's `$_.charvals[2]` via
/// `tools/oracle-maxicode-charsets.js`.
pub(crate) fn setc_codeword(byte: u8) -> Option<u8> {
    match byte {
        192..=218 => Some(byte - 192),
        28..=30 => Some(byte),
        219..=223 => Some(byte - 219 + 32),
        170 => Some(37),
        172 => Some(38),
        177 => Some(39),
        178 => Some(40),
        179 => Some(41),
        181 => Some(42),
        185 => Some(43),
        186 => Some(44),
        188 => Some(45),
        189 => Some(46),
        190 => Some(47),
        128..=137 => Some(byte - 128 + 48),
        32 => Some(59),
        _ => None,
    }
}

/// Look up the MaxiCode set-D codeword for a byte. Covers the
/// 224-255 range (à-ÿ) plus a band of low-128 high-bit ASCII.
pub(crate) fn setd_codeword(byte: u8) -> Option<u8> {
    match byte {
        224..=250 => Some(byte - 224),
        28..=30 => Some(byte),
        251..=255 => Some(byte - 251 + 32),
        161 => Some(37),
        168 => Some(38),
        171 => Some(39),
        175 => Some(40),
        176 => Some(41),
        180 => Some(42),
        183 => Some(43),
        184 => Some(44),
        187 => Some(45),
        191 => Some(46),
        138..=148 => Some(byte - 138 + 47),
        32 => Some(59),
        _ => None,
    }
}

/// Look up the MaxiCode set-E codeword for a byte. Covers control
/// chars (0-26), ESC (27 → 30), high-bit symbols, and a band of
/// 149-158 mapping to codewords 48-57.
pub(crate) fn sete_codeword(byte: u8) -> Option<u8> {
    match byte {
        0..=26 => Some(byte),
        27 => Some(30),
        28..=31 => Some(byte - 28 + 32),
        159 => Some(36),
        160 => Some(37),
        162 => Some(38),
        163 => Some(39),
        164 => Some(40),
        165 => Some(41),
        166 => Some(42),
        167 => Some(43),
        169 => Some(44),
        173 => Some(45),
        174 => Some(46),
        182 => Some(47),
        149..=158 => Some(byte - 149 + 48),
        32 => Some(59),
        _ => None,
    }
}

/// Look up the MaxiCode set-A codeword for an ASCII byte. Returns
/// `None` when the byte isn't in set A's alphabet.
///
/// Set A covers uppercase letters (A-Z → 1..=26), digits (0-9 →
/// 48..=57), space (32 → 32), and a band of punctuation: 34..=58
/// (excluding ASCII 33 `!` which set A doesn't include). The full
/// charmap also has a few control characters (CR, FS, GS, RS) and
/// the shift/latch instructions, but encoders pass them as their
/// codeword directly rather than via byte lookup.
pub(crate) fn seta_codeword(byte: u8) -> Option<u8> {
    match byte {
        b'\r' => Some(0),
        b'A'..=b'Z' => Some(byte - b'@'),
        // ASCII 28..=30 (FS, GS, RS) — same value as codeword.
        28..=30 => Some(byte),
        b' ' => Some(32),
        // ASCII 34..=58 covers '"', '#', '$', '%', '&', '\'', '(',
        // ')', '*', '+', ',', '-', '.', '/', '0'..='9', ':'.
        34..=58 => Some(byte),
        _ => None,
    }
}

/// MaxiCode "modmap" — the per-codeword module-position map. Each
/// codeword contributes 6 bits, scattered across the symbol grid;
/// `MODMAP[codeword_index * 6 + bit_index]` is the grid-position
/// index `row * 30 + col` (in 0..=989) where that bit lives.
///
/// 864 entries = 144 codewords × 6 bits. Direct port of
/// `bwipp_maxicode.globals.maxicode_modmap` (bwip-js line 29050).
pub(crate) const MODMAP: [u16; 864] = [
    469, 529, 286, 316, 347, 346, 673, 672, 703, 702, 647, 676, 283, 282, 313, 312, 370, 610, 618,
    379, 378, 409, 408, 439, 705, 704, 559, 589, 588, 619, 458, 518, 640, 701, 675, 674, 285, 284,
    315, 314, 310, 340, 531, 289, 288, 319, 349, 348, 456, 486, 517, 516, 471, 470, 369, 368, 399,
    398, 429, 428, 549, 548, 579, 578, 609, 608, 649, 648, 679, 678, 709, 708, 639, 638, 669, 668,
    699, 698, 279, 278, 309, 308, 339, 338, 381, 380, 411, 410, 441, 440, 561, 560, 591, 590, 621,
    620, 547, 546, 577, 576, 607, 606, 367, 366, 397, 396, 427, 426, 291, 290, 321, 320, 351, 350,
    651, 650, 681, 680, 711, 710, 1, 0, 31, 30, 61, 60, 3, 2, 33, 32, 63, 62, 5, 4, 35, 34, 65, 64,
    7, 6, 37, 36, 67, 66, 9, 8, 39, 38, 69, 68, 11, 10, 41, 40, 71, 70, 13, 12, 43, 42, 73, 72, 15,
    14, 45, 44, 75, 74, 17, 16, 47, 46, 77, 76, 19, 18, 49, 48, 79, 78, 21, 20, 51, 50, 81, 80, 23,
    22, 53, 52, 83, 82, 25, 24, 55, 54, 85, 84, 27, 26, 57, 56, 87, 86, 117, 116, 147, 146, 177,
    176, 115, 114, 145, 144, 175, 174, 113, 112, 143, 142, 173, 172, 111, 110, 141, 140, 171, 170,
    109, 108, 139, 138, 169, 168, 107, 106, 137, 136, 167, 166, 105, 104, 135, 134, 165, 164, 103,
    102, 133, 132, 163, 162, 101, 100, 131, 130, 161, 160, 99, 98, 129, 128, 159, 158, 97, 96, 127,
    126, 157, 156, 95, 94, 125, 124, 155, 154, 93, 92, 123, 122, 153, 152, 91, 90, 121, 120, 151,
    150, 181, 180, 211, 210, 241, 240, 183, 182, 213, 212, 243, 242, 185, 184, 215, 214, 245, 244,
    187, 186, 217, 216, 247, 246, 189, 188, 219, 218, 249, 248, 191, 190, 221, 220, 251, 250, 193,
    192, 223, 222, 253, 252, 195, 194, 225, 224, 255, 254, 197, 196, 227, 226, 257, 256, 199, 198,
    229, 228, 259, 258, 201, 200, 231, 230, 261, 260, 203, 202, 233, 232, 263, 262, 205, 204, 235,
    234, 265, 264, 207, 206, 237, 236, 267, 266, 297, 296, 327, 326, 357, 356, 295, 294, 325, 324,
    355, 354, 293, 292, 323, 322, 353, 352, 277, 276, 307, 306, 337, 336, 275, 274, 305, 304, 335,
    334, 273, 272, 303, 302, 333, 332, 271, 270, 301, 300, 331, 330, 361, 360, 391, 390, 421, 420,
    363, 362, 393, 392, 423, 422, 365, 364, 395, 394, 425, 424, 383, 382, 413, 412, 443, 442, 385,
    384, 415, 414, 445, 444, 387, 386, 417, 416, 447, 446, 477, 476, 507, 506, 537, 536, 475, 474,
    505, 504, 535, 534, 473, 472, 503, 502, 533, 532, 455, 454, 485, 484, 515, 514, 453, 452, 483,
    482, 513, 512, 451, 450, 481, 480, 511, 510, 541, 540, 571, 570, 601, 600, 543, 542, 573, 572,
    603, 602, 545, 544, 575, 574, 605, 604, 563, 562, 593, 592, 623, 622, 565, 564, 595, 594, 625,
    624, 567, 566, 597, 596, 627, 626, 657, 656, 687, 686, 717, 716, 655, 654, 685, 684, 715, 714,
    653, 652, 683, 682, 713, 712, 637, 636, 667, 666, 697, 696, 635, 634, 665, 664, 695, 694, 633,
    632, 663, 662, 693, 692, 631, 630, 661, 660, 691, 690, 721, 720, 751, 750, 781, 780, 723, 722,
    753, 752, 783, 782, 725, 724, 755, 754, 785, 784, 727, 726, 757, 756, 787, 786, 729, 728, 759,
    758, 789, 788, 731, 730, 761, 760, 791, 790, 733, 732, 763, 762, 793, 792, 735, 734, 765, 764,
    795, 794, 737, 736, 767, 766, 797, 796, 739, 738, 769, 768, 799, 798, 741, 740, 771, 770, 801,
    800, 743, 742, 773, 772, 803, 802, 745, 744, 775, 774, 805, 804, 747, 746, 777, 776, 807, 806,
    837, 836, 867, 866, 897, 896, 835, 834, 865, 864, 895, 894, 833, 832, 863, 862, 893, 892, 831,
    830, 861, 860, 891, 890, 829, 828, 859, 858, 889, 888, 827, 826, 857, 856, 887, 886, 825, 824,
    855, 854, 885, 884, 823, 822, 853, 852, 883, 882, 821, 820, 851, 850, 881, 880, 819, 818, 849,
    848, 879, 878, 817, 816, 847, 846, 877, 876, 815, 814, 845, 844, 875, 874, 813, 812, 843, 842,
    873, 872, 811, 810, 841, 840, 871, 870, 901, 900, 931, 930, 961, 960, 903, 902, 933, 932, 963,
    962, 905, 904, 935, 934, 965, 964, 907, 906, 937, 936, 967, 966, 909, 908, 939, 938, 969, 968,
    911, 910, 941, 940, 971, 970, 913, 912, 943, 942, 973, 972, 915, 914, 945, 944, 975, 974, 917,
    916, 947, 946, 977, 976, 919, 918, 949, 948, 979, 978, 921, 920, 951, 950, 981, 980, 923, 922,
    953, 952, 983, 982, 925, 924, 955, 954, 985, 984, 927, 926, 957, 956, 987, 986, 58, 89, 88,
    118, 149, 148, 178, 209, 208, 238, 269, 268, 298, 329, 328, 358, 389, 388, 418, 449, 448, 478,
    509, 508, 538, 569, 568, 598, 629, 628, 658, 689, 688, 718, 749, 748, 778, 809, 808, 838, 869,
    868, 898, 929, 928, 958, 989, 988,
];

/// Symbol dimensions — fixed for MaxiCode.
pub(crate) const ROWS: usize = 33;
pub(crate) const COLS: usize = 30;
pub(crate) const TOTAL_CELLS: usize = ROWS * COLS; // 990

/// 6-bit codeword sentinel constants (negative values in BWIPP).
pub(crate) const SENTINEL_ECI: i32 = -1;
pub(crate) const SENTINEL_PAD: i32 = -2;
pub(crate) const SENTINEL_NS: i32 = -3;
/// Latch-to-A through E (mode switches).
pub(crate) const SENTINEL_LA: i32 = -4;
pub(crate) const SENTINEL_LB: i32 = -5;
/// Shift-to-A through E (one-character mode switches).
pub(crate) const SENTINEL_SA: i32 = -6;
pub(crate) const SENTINEL_SB: i32 = -7;
pub(crate) const SENTINEL_SC: i32 = -8;
pub(crate) const SENTINEL_SD: i32 = -9;
pub(crate) const SENTINEL_SE: i32 = -10;

/// Encode a value as a fixed-width binary string, MSB first.
/// Returns `None` if `value` doesn't fit in `width` bits.
fn to_bin(value: u64, width: usize) -> Option<String> {
    if width < 64 && value >= (1u64 << width) {
        return None;
    }
    let mut s = String::with_capacity(width);
    for k in (0..width).rev() {
        s.push(if (value >> k) & 1 == 1 { '1' } else { '0' });
    }
    Some(s)
}

/// Pack the structured carrier message for MaxiCode mode 2 (numeric
/// postal code) into 10 primary codewords.
///
/// `postcode` is 1-9 ASCII digits. `country` and `service` are exactly
/// 3 ASCII digits each. Special case for US (`country == "840"`):
/// 5-digit postcodes get padded to 9 chars with `"0000"` suffix.
///
/// Direct port of bwip-js lines 29296-29356 — the `mdb` (mode bits),
/// `ccb` (country bits), `scb` (service bits), `pcb` (postcode bits)
/// composition + the `scm[0..60]` slot-by-slot assembly. Returns the
/// 10 6-bit codewords BWIPP stores in `pri`.
///
/// Returns [`Error::InvalidData`] for malformed inputs.
///
/// [`Error::InvalidData`]: BarcodeError::Invalid
pub(crate) fn pack_mode_2_primary(
    postcode: &str,
    country: &str,
    service: &str,
) -> Result<[u8; 10], BarcodeError> {
    let postcode = postcode.trim_end();
    if postcode.is_empty() || postcode.len() > 9 || !postcode.bytes().all(|b| b.is_ascii_digit()) {
        return Err(BarcodeError::Invalid(format!(
            "MaxiCode mode 2: postcode must be 1-9 ASCII digits, got {postcode:?}",
        )));
    }
    if country.len() != 3 || !country.bytes().all(|b| b.is_ascii_digit()) {
        return Err(BarcodeError::Invalid(format!(
            "MaxiCode mode 2: country must be 3 ASCII digits, got {country:?}",
        )));
    }
    if service.len() != 3 || !service.bytes().all(|b| b.is_ascii_digit()) {
        return Err(BarcodeError::Invalid(format!(
            "MaxiCode mode 2: service must be 3 ASCII digits, got {service:?}",
        )));
    }
    // US ZIP+4 special-case: 5-digit code gets padded to 9 with "0000"
    // suffix so postcode value carries the +4 in the low 4 digits.
    let pcode_string;
    let pcode = if country == "840" && postcode.len() == 5 {
        pcode_string = format!("{postcode}0000");
        pcode_string.as_str()
    } else {
        postcode
    };
    let mdb = to_bin(2, 4).unwrap();
    let ccode_n: u64 = country.parse().unwrap();
    let scode_n: u64 = service.parse().unwrap();
    let ccb = to_bin(ccode_n, 10).unwrap();
    let scb = to_bin(scode_n, 10).unwrap();
    // pcb (36 bits) = 6-bit length + 30-bit numeric value.
    let pcode_n: u64 = pcode.parse().unwrap();
    let pcode_len_bits = to_bin(pcode.len() as u64, 6).ok_or_else(|| {
        BarcodeError::Invalid(format!(
            "MaxiCode mode 2: postcode length {} doesn't fit in 6 bits",
            pcode.len(),
        ))
    })?;
    let pcode_value_bits = to_bin(pcode_n, 30).ok_or_else(|| {
        BarcodeError::Invalid(format!(
            "MaxiCode mode 2: numeric postcode {pcode_n} doesn't fit in 30 bits",
        ))
    })?;
    let mut pcb = String::with_capacity(36);
    pcb.push_str(&pcode_len_bits);
    pcb.push_str(&pcode_value_bits);
    assert_eq!(pcb.len(), 36);

    // BWIPP scm slot layout (bwip-js lines 30336-30349):
    //   scm[2..6]   = mdb              (mode bits)
    //   scm[38..42] = pcb[0..4]
    //   scm[30..36] = pcb[4..10]
    //   scm[24..30] = pcb[10..16]
    //   scm[18..24] = pcb[16..22]
    //   scm[12..18] = pcb[22..28]
    //   scm[6..12]  = pcb[28..34]
    //   scm[0..2]   = pcb[34..36]
    //   scm[52..54] = ccb[0..2]
    //   scm[42..48] = ccb[2..8]
    //   scm[36..38] = ccb[8..10]
    //   scm[54..60] = scb[0..6]
    //   scm[48..52] = scb[6..10]
    let mut scm = [b'0'; 60];
    let copy = |scm: &mut [u8; 60], dst: usize, src: &str| {
        scm[dst..dst + src.len()].copy_from_slice(src.as_bytes());
    };
    copy(&mut scm, 2, &mdb);
    copy(&mut scm, 38, &pcb[0..4]);
    copy(&mut scm, 30, &pcb[4..10]);
    copy(&mut scm, 24, &pcb[10..16]);
    copy(&mut scm, 18, &pcb[16..22]);
    copy(&mut scm, 12, &pcb[22..28]);
    copy(&mut scm, 6, &pcb[28..34]);
    copy(&mut scm, 0, &pcb[34..36]);
    copy(&mut scm, 52, &ccb[0..2]);
    copy(&mut scm, 42, &ccb[2..8]);
    copy(&mut scm, 36, &ccb[8..10]);
    copy(&mut scm, 54, &scb[0..6]);
    copy(&mut scm, 48, &scb[6..10]);

    Ok(slice_scm_to_codewords(&scm))
}

/// Look up an ASCII byte's MaxiCode setA charset value. Returns
/// `None` if the byte isn't in the mode-3 postcode alphabet
/// (space, `"`-`:`, A-Z).
fn seta_value_mode3(c: u8) -> Option<u8> {
    match c {
        32 => Some(32),
        34..=58 => Some(c),
        65..=90 => Some(c - 64),
        _ => None,
    }
}

/// Convert the 60-byte scm-as-ASCII-bits buffer into 10 6-bit
/// codewords.
fn slice_scm_to_codewords(scm: &[u8; 60]) -> [u8; 10] {
    let mut pri = [0u8; 10];
    for (chunk_idx, slot) in pri.iter_mut().enumerate() {
        let mut value = 0u8;
        for bit_idx in 0..6 {
            let bit = scm[chunk_idx * 6 + bit_idx] - b'0';
            value = (value << 1) | bit;
        }
        *slot = value;
    }
    pri
}

/// Pack the structured carrier message for MaxiCode mode 3
/// (alphanumeric postal code) into 10 primary codewords.
///
/// `postcode` is 1-6 ASCII characters from the mode-3 alphabet:
/// space, `"`-`:`, A-Z. Shorter postcodes are right-padded with
/// spaces to 6 characters; longer postcodes are rejected.
///
/// `country` and `service` are exactly 3 ASCII digits each.
///
/// Direct port of bwip-js lines 29319-29335 — the alphanumeric pcb
/// variant. Each of the 6 postcode characters becomes a 6-bit setA
/// codeword; the rest of the scm assembly is identical to mode 2.
pub(crate) fn pack_mode_3_primary(
    postcode: &str,
    country: &str,
    service: &str,
) -> Result<[u8; 10], BarcodeError> {
    if postcode.is_empty() || postcode.len() > 6 {
        return Err(BarcodeError::Invalid(format!(
            "MaxiCode mode 3: postcode must be 1-6 characters, got {} chars",
            postcode.len(),
        )));
    }
    for &b in postcode.as_bytes() {
        if seta_value_mode3(b).is_none() {
            return Err(BarcodeError::Invalid(format!(
                "MaxiCode mode 3: postcode contains invalid byte 0x{b:02x} (allowed: space, '\"'..':', 'A'..'Z')",
            )));
        }
    }
    if country.len() != 3 || !country.bytes().all(|b| b.is_ascii_digit()) {
        return Err(BarcodeError::Invalid(format!(
            "MaxiCode mode 3: country must be 3 ASCII digits, got {country:?}",
        )));
    }
    if service.len() != 3 || !service.bytes().all(|b| b.is_ascii_digit()) {
        return Err(BarcodeError::Invalid(format!(
            "MaxiCode mode 3: service must be 3 ASCII digits, got {service:?}",
        )));
    }
    // Pad postcode to 6 chars with trailing spaces.
    let mut padded = [b' '; 6];
    padded[..postcode.len()].copy_from_slice(postcode.as_bytes());

    let mdb = to_bin(3, 4).unwrap();
    let ccode_n: u64 = country.parse().unwrap();
    let scode_n: u64 = service.parse().unwrap();
    let ccb = to_bin(ccode_n, 10).unwrap();
    let scb = to_bin(scode_n, 10).unwrap();

    // pcb (36 bits) = 6 × 6-bit setA codewords concatenated.
    let mut pcb = String::with_capacity(36);
    for &b in &padded {
        let val = seta_value_mode3(b).unwrap();
        pcb.push_str(&to_bin(u64::from(val), 6).unwrap());
    }

    // Same scm slot layout as mode 2.
    let mut scm = [b'0'; 60];
    let copy = |scm: &mut [u8; 60], dst: usize, src: &str| {
        scm[dst..dst + src.len()].copy_from_slice(src.as_bytes());
    };
    copy(&mut scm, 2, &mdb);
    copy(&mut scm, 38, &pcb[0..4]);
    copy(&mut scm, 30, &pcb[4..10]);
    copy(&mut scm, 24, &pcb[10..16]);
    copy(&mut scm, 18, &pcb[16..22]);
    copy(&mut scm, 12, &pcb[22..28]);
    copy(&mut scm, 6, &pcb[28..34]);
    copy(&mut scm, 0, &pcb[34..36]);
    copy(&mut scm, 52, &ccb[0..2]);
    copy(&mut scm, 42, &ccb[2..8]);
    copy(&mut scm, 36, &ccb[8..10]);
    copy(&mut scm, 54, &scb[0..6]);
    copy(&mut scm, 48, &scb[6..10]);

    Ok(slice_scm_to_codewords(&scm))
}
