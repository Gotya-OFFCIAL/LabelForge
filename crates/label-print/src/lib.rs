//! Transport layer for label jobs.
//!
//! Two paths mirror the two common production setups:
//! - Windows RAW spooler (`StartDocPrinter` + `WritePrinter`) for TSPL bytes.
//! - TCP port 9100 for network-attached thermal printers.
//!
//! GDI printing through a vendor driver will be added on top of the same
//! `PrintJob` interface; the renderer already emits 1-bit data at the driver's
//! resolution.

use std::io::{self, Write};
use std::net::TcpStream;
#[cfg(windows)]
use std::os::windows::ffi::OsStrExt;
use std::time::Duration;
use thiserror::Error;

#[derive(Debug, Error)]
pub enum PrintError {
    #[error("printer error: {0}")]
    Printer(String),
    #[error("network error: {0}")]
    Network(String),
    #[error("I/O error: {0}")]
    Io(#[from] io::Error),
}

#[cfg(windows)]
fn wide(value: &str) -> Vec<u16> {
    std::ffi::OsStr::new(value)
        .encode_wide()
        .chain(Some(0))
        .collect()
}

#[cfg(windows)]
#[derive(Debug, Clone)]
pub struct PrintJob {
    pub id: u32,
    pub document: String,
    pub status: String,
    pub pages: u32,
    pub pages_printed: u32,
    pub submitted: String,
}

/// Enumerate queued jobs on a Windows printer.
#[cfg(windows)]
pub fn list_jobs(printer: &str) -> Result<Vec<PrintJob>, PrintError> {
    use std::ffi::c_void;
    use std::ptr;

    type Handle = *mut c_void;

    #[repr(C)]
    struct SystemTime {
        year: u16,
        month: u16,
        day_of_week: u16,
        day: u16,
        hour: u16,
        minute: u16,
        second: u16,
        milliseconds: u16,
    }

    #[repr(C)]
    struct JobInfo1W {
        job_id: u32,
        p_printer_name: *const u16,
        p_machine_name: *const u16,
        p_user_name: *const u16,
        p_document: *const u16,
        p_datatype: *const u16,
        p_status: *const u16,
        status: u32,
        priority: u32,
        position: u32,
        total_pages: u32,
        pages_printed: u32,
        submitted: SystemTime,
    }

    #[link(name = "winspool")]
    unsafe extern "system" {
        fn OpenPrinterW(
            p_printer_name: *const u16,
            ph_printer: *mut Handle,
            p_default: *mut c_void,
        ) -> i32;
        fn ClosePrinter(h_printer: Handle) -> i32;
        fn EnumJobsW(
            h_printer: Handle,
            first_job: u32,
            no_jobs: u32,
            level: u32,
            p_job: *mut u8,
            cb_buf: u32,
            pcb_needed: *mut u32,
            pc_returned: *mut u32,
        ) -> i32;
    }

    unsafe fn wide_string(ptr: *const u16) -> String {
        if ptr.is_null() {
            return String::new();
        }
        let mut len = 0;
        unsafe {
            while *ptr.add(len) != 0 {
                len += 1;
            }
        }
        String::from_utf16_lossy(unsafe { std::slice::from_raw_parts(ptr, len) })
    }

    let printer_w = wide(printer);
    let mut handle: Handle = ptr::null_mut();
    if unsafe { OpenPrinterW(printer_w.as_ptr(), &mut handle, ptr::null_mut()) } == 0 {
        return Err(PrintError::Printer(format!(
            "OpenPrinterW failed for {printer}: {}",
            io::Error::last_os_error()
        )));
    }

    let mut buffer = vec![0u64; 8192];
    let result = loop {
        let mut needed = 0u32;
        let mut returned = 0u32;
        let ok = unsafe {
            EnumJobsW(
                handle,
                0,
                99,
                1,
                buffer.as_mut_ptr() as *mut u8,
                (buffer.len() * 8) as u32,
                &mut needed,
                &mut returned,
            )
        };
        if ok != 0 {
            let jobs = unsafe {
                std::slice::from_raw_parts(buffer.as_ptr() as *const JobInfo1W, returned as usize)
            };
            let out = jobs
                .iter()
                .map(|job| {
                    let status = unsafe { wide_string(job.p_status) };
                    PrintJob {
                        id: job.job_id,
                        document: unsafe { wide_string(job.p_document) },
                        status: if status.is_empty() {
                            format!("0x{:X}", job.status)
                        } else {
                            status
                        },
                        pages: job.total_pages,
                        pages_printed: job.pages_printed,
                        submitted: format!(
                            "{:04}-{:02}-{:02} {:02}:{:02}:{:02}",
                            job.submitted.year,
                            job.submitted.month,
                            job.submitted.day,
                            job.submitted.hour,
                            job.submitted.minute,
                            job.submitted.second
                        ),
                    }
                })
                .collect::<Vec<_>>();
            break Ok(out);
        }
        let err = io::Error::last_os_error();
        if err.raw_os_error() == Some(122) && needed as usize > buffer.len() * 8 {
            buffer = vec![0u64; (needed as usize).div_ceil(8)];
            continue;
        }
        break Err(PrintError::Printer(format!(
            "EnumJobsW failed for {printer}: {err}"
        )));
    };
    unsafe {
        ClosePrinter(handle);
    }
    result
}

/// Cancel a queued Windows print job.
#[cfg(windows)]
pub fn cancel_job(printer: &str, job_id: u32) -> Result<(), PrintError> {
    use std::ffi::c_void;
    use std::ptr;

    type Handle = *mut c_void;

    #[link(name = "winspool")]
    unsafe extern "system" {
        fn OpenPrinterW(
            p_printer_name: *const u16,
            ph_printer: *mut Handle,
            p_default: *mut c_void,
        ) -> i32;
        fn ClosePrinter(h_printer: Handle) -> i32;
        fn SetJobW(
            h_printer: Handle,
            job_id: u32,
            level: u32,
            p_job: *const u8,
            command: u32,
        ) -> i32;
    }

    const JOB_CONTROL_CANCEL: u32 = 3;
    let printer_w = wide(printer);
    let mut handle: Handle = ptr::null_mut();
    if unsafe { OpenPrinterW(printer_w.as_ptr(), &mut handle, ptr::null_mut()) } == 0 {
        return Err(PrintError::Printer(format!(
            "OpenPrinterW failed for {printer}: {}",
            io::Error::last_os_error()
        )));
    }
    let ok = unsafe { SetJobW(handle, job_id, 0, ptr::null(), JOB_CONTROL_CANCEL) };
    let err = if ok == 0 {
        Some(io::Error::last_os_error())
    } else {
        None
    };
    unsafe {
        ClosePrinter(handle);
    }
    match err {
        Some(err) => Err(PrintError::Printer(format!(
            "SetJobW cancel failed for job {job_id}: {err}"
        ))),
        None => Ok(()),
    }
}

/// Send a raw job to a Windows printer queue.
#[cfg(windows)]
pub fn send_raw(printer: &str, data: &[u8], job_name: &str) -> Result<usize, PrintError> {
    use std::ffi::c_void;
    use std::ptr;

    type Handle = *mut c_void;

    #[repr(C)]
    struct DocInfo1W {
        p_doc_name: *const u16,
        p_output_file: *const u16,
        p_datatype: *const u16,
    }

    #[link(name = "winspool")]
    unsafe extern "system" {
        fn OpenPrinterW(
            p_printer_name: *const u16,
            ph_printer: *mut Handle,
            p_default: *mut c_void,
        ) -> i32;
        fn ClosePrinter(h_printer: Handle) -> i32;
        fn StartDocPrinterW(h_printer: Handle, level: u32, p_doc_info: *const DocInfo1W) -> u32;
        fn StartPagePrinter(h_printer: Handle) -> i32;
        fn WritePrinter(
            h_printer: Handle,
            p_buf: *const c_void,
            cb_buf: u32,
            pc_written: *mut u32,
        ) -> i32;
        fn EndPagePrinter(h_printer: Handle) -> i32;
        fn EndDocPrinter(h_printer: Handle) -> i32;
    }

    let printer_w = wide(printer);
    let job_w = wide(job_name);
    let raw_w = wide("RAW");
    let mut handle: Handle = ptr::null_mut();
    let opened = unsafe { OpenPrinterW(printer_w.as_ptr(), &mut handle, ptr::null_mut()) };
    if opened == 0 {
        return Err(PrintError::Printer(format!(
            "OpenPrinterW failed for {printer}: {}",
            io::Error::last_os_error()
        )));
    }
    let result = (|| -> Result<usize, PrintError> {
        let doc = DocInfo1W {
            p_doc_name: job_w.as_ptr(),
            p_output_file: ptr::null(),
            p_datatype: raw_w.as_ptr(),
        };
        if unsafe { StartDocPrinterW(handle, 1, &doc) } == 0 {
            return Err(PrintError::Printer(format!(
                "StartDocPrinterW failed: {}",
                io::Error::last_os_error()
            )));
        }
        let mut started_page = false;
        let mut written_total = 0usize;
        let outcome = (|| -> Result<(), PrintError> {
            if unsafe { StartPagePrinter(handle) } == 0 {
                return Err(PrintError::Printer(format!(
                    "StartPagePrinter failed: {}",
                    io::Error::last_os_error()
                )));
            }
            started_page = true;
            // Spooler takes a 32-bit length; split unusually large jobs.
            for chunk in data.chunks(1024 * 1024) {
                let mut written = 0u32;
                let ok = unsafe {
                    WritePrinter(
                        handle,
                        chunk.as_ptr() as *const c_void,
                        chunk.len() as u32,
                        &mut written,
                    )
                };
                if ok == 0 || written as usize != chunk.len() {
                    return Err(PrintError::Printer(format!(
                        "WritePrinter failed: {}",
                        io::Error::last_os_error()
                    )));
                }
                written_total += written as usize;
            }
            Ok(())
        })();
        if started_page {
            unsafe { EndPagePrinter(handle) };
        }
        unsafe { EndDocPrinter(handle) };
        outcome?;
        Ok(written_total)
    })();
    unsafe { ClosePrinter(handle) };
    result
}

#[cfg(not(windows))]
pub fn send_raw(_printer: &str, _data: &[u8], _job_name: &str) -> Result<usize, PrintError> {
    Err(PrintError::Printer(
        "Raw Windows printing is only available on Windows".to_string(),
    ))
}

/// Send a TSPL job to a network printer (usually port 9100).
pub fn send_tcp(host: &str, port: u16, data: &[u8]) -> Result<usize, PrintError> {
    if host.trim().is_empty() {
        return Err(PrintError::Network("empty printer host".to_string()));
    }
    let mut stream = TcpStream::connect((host, port))
        .map_err(|err| PrintError::Network(format!("connect {host}:{port}: {err}")))?;
    stream
        .set_write_timeout(Some(Duration::from_secs(15)))
        .map_err(|err| PrintError::Network(err.to_string()))?;
    stream
        .write_all(data)
        .map_err(|err| PrintError::Network(format!("write {host}:{port}: {err}")))?;
    stream
        .flush()
        .map_err(|err| PrintError::Network(err.to_string()))?;
    Ok(data.len())
}

/// Return the Windows default printer name, if any.
#[cfg(windows)]
pub fn default_printer() -> Option<String> {
    #[link(name = "winspool")]
    unsafe extern "system" {
        fn GetDefaultPrinterW(psz_buffer: *mut u16, pcch_buffer: *mut u32) -> i32;
    }
    let mut size = 0u32;
    unsafe {
        GetDefaultPrinterW(std::ptr::null_mut(), &mut size);
    }
    if size == 0 {
        return None;
    }
    let mut buf = vec![0u16; size as usize];
    let ok = unsafe { GetDefaultPrinterW(buf.as_mut_ptr(), &mut size) };
    if ok == 0 {
        return None;
    }
    let end = buf.iter().position(|&c| c == 0).unwrap_or(buf.len());
    Some(String::from_utf16_lossy(&buf[..end]))
}

#[cfg(not(windows))]
pub fn default_printer() -> Option<String> {
    None
}

/// Print a packed 1-bit image through a Windows printer driver.
///
/// `bits` is row-major, MSB first, 1 = black, and must match
/// `((width + 7) / 8) * height`.
#[allow(clippy::too_many_arguments)]
#[cfg(windows)]
pub fn print_gdi(
    printer: &str,
    width: u32,
    height: u32,
    bits: &[u8],
    width_mm: f64,
    height_mm: f64,
    dpi: f64,
    copies: u32,
    job_name: &str,
) -> Result<u32, PrintError> {
    use std::ffi::c_void;
    use std::os::windows::ffi::OsStrExt;
    use std::ptr;

    type Handle = *mut c_void;
    type Hdc = *mut c_void;

    #[repr(C)]
    struct DocInfoW {
        cb_size: i32,
        doc_name: *const u16,
        output: *const u16,
        datatype: *const u16,
        fw_type: u32,
    }

    #[link(name = "winspool")]
    unsafe extern "system" {
        fn OpenPrinterW(
            p_printer_name: *const u16,
            ph_printer: *mut Handle,
            p_default: *mut c_void,
        ) -> i32;
        fn ClosePrinter(h_printer: Handle) -> i32;
        fn DocumentPropertiesW(
            hwnd: *mut c_void,
            h_printer: Handle,
            p_device_name: *const u16,
            p_dev_mode_out: *mut u8,
            p_dev_mode_in: *mut u8,
            mode: u32,
        ) -> i32;
    }

    #[link(name = "gdi32")]
    unsafe extern "system" {
        fn CreateDCW(
            driver: *const u16,
            device: *const u16,
            port: *const u16,
            dev_mode: *const u8,
        ) -> Hdc;
        fn DeleteDC(hdc: Hdc) -> i32;
        fn StartDocW(hdc: Hdc, doc_info: *const DocInfoW) -> i32;
        fn StartPage(hdc: Hdc) -> i32;
        fn EndPage(hdc: Hdc) -> i32;
        fn EndDoc(hdc: Hdc) -> i32;
        fn AbortDoc(hdc: Hdc) -> i32;
        fn SetStretchBltMode(hdc: Hdc, mode: i32) -> i32;
        fn StretchDIBits(
            hdc: Hdc,
            x_dest: i32,
            y_dest: i32,
            dest_w: i32,
            dest_h: i32,
            x_src: i32,
            y_src: i32,
            src_w: i32,
            src_h: i32,
            bits: *const c_void,
            bitmap_info: *const c_void,
            usage: u32,
            rop: u32,
        ) -> i32;
        fn GetDeviceCaps(hdc: Hdc, index: i32) -> i32;
    }

    fn wide(s: &str) -> Vec<u16> {
        std::ffi::OsStr::new(s)
            .encode_wide()
            .chain(Some(0))
            .collect()
    }

    const DM_OUT_BUFFER: u32 = 2;
    const DM_IN_BUFFER: u32 = 8;
    const DM_ORIENTATION: u32 = 0x1;
    const DM_PAPERSIZE: u32 = 0x2;
    const DM_PAPERLENGTH: u32 = 0x4;
    const DM_PAPERWIDTH: u32 = 0x8;
    const DMPAPER_USER: i16 = 256;
    const LOGPIXELSX: i32 = 88;
    const LOGPIXELSY: i32 = 90;
    const PHYSICALOFFSETX: i32 = 112;
    const PHYSICALOFFSETY: i32 = 113;
    const SRCCOPY: u32 = 0x00CC0020;

    let printer_w = wide(printer);
    let job_w = wide(job_name);
    let mut handle: Handle = ptr::null_mut();
    let opened = unsafe { OpenPrinterW(printer_w.as_ptr(), &mut handle, ptr::null_mut()) };
    if opened == 0 {
        return Err(PrintError::Printer(format!(
            "OpenPrinterW failed for {printer}: {}",
            io::Error::last_os_error()
        )));
    }
    let result = (|| -> Result<u32, PrintError> {
        let size = unsafe {
            DocumentPropertiesW(
                ptr::null_mut(),
                handle,
                printer_w.as_ptr(),
                ptr::null_mut(),
                ptr::null_mut(),
                0,
            )
        };
        if size <= 0 {
            return Err(PrintError::Printer(
                "DocumentPropertiesW could not read the DEVMODE".to_string(),
            ));
        }
        let mut devmode = vec![0u8; size as usize];
        if unsafe {
            DocumentPropertiesW(
                ptr::null_mut(),
                handle,
                printer_w.as_ptr(),
                devmode.as_mut_ptr(),
                ptr::null_mut(),
                DM_OUT_BUFFER,
            )
        } < 0
        {
            return Err(PrintError::Printer(
                "DocumentPropertiesW could not return the DEVMODE".to_string(),
            ));
        }
        // DEVMODE layout is fixed: dmFields at byte 72, orientation/paper at 76..82.
        if devmode.len() >= 84 {
            let fields = u32::from_le_bytes([devmode[72], devmode[73], devmode[74], devmode[75]]);
            let fields = fields | DM_ORIENTATION | DM_PAPERSIZE | DM_PAPERLENGTH | DM_PAPERWIDTH;
            devmode[72..76].copy_from_slice(&fields.to_le_bytes());
            devmode[76..78].copy_from_slice(&1i16.to_le_bytes()); // portrait
            devmode[78..80].copy_from_slice(&DMPAPER_USER.to_le_bytes());
            devmode[80..82].copy_from_slice(&((height_mm * 10.0).round() as i16).to_le_bytes());
            devmode[82..84].copy_from_slice(&((width_mm * 10.0).round() as i16).to_le_bytes());
            let mut out = vec![0u8; size as usize];
            if unsafe {
                DocumentPropertiesW(
                    ptr::null_mut(),
                    handle,
                    printer_w.as_ptr(),
                    out.as_mut_ptr(),
                    devmode.as_mut_ptr(),
                    DM_IN_BUFFER | DM_OUT_BUFFER,
                )
            } >= 0
            {
                devmode = out;
            }
        }

        let driver = wide("WINSPOOL");
        let hdc = unsafe {
            CreateDCW(
                driver.as_ptr(),
                printer_w.as_ptr(),
                ptr::null(),
                devmode.as_ptr(),
            )
        };
        if hdc.is_null() {
            return Err(PrintError::Printer(format!(
                "CreateDCW failed: {}",
                io::Error::last_os_error()
            )));
        }
        let output = (|| -> Result<u32, PrintError> {
            let doc = DocInfoW {
                cb_size: std::mem::size_of::<DocInfoW>() as i32,
                doc_name: job_w.as_ptr(),
                output: ptr::null(),
                datatype: ptr::null(),
                fw_type: 0,
            };
            if unsafe { StartDocW(hdc, &doc) } <= 0 {
                return Err(PrintError::Printer(format!(
                    "StartDocW failed: {}",
                    io::Error::last_os_error()
                )));
            }
            let mut pages = 0u32;
            let source_stride = width.div_ceil(8) as usize;
            let target_stride = (source_stride + 3) & !3;
            let mut padded = Vec::with_capacity(target_stride * height as usize);
            for y in 0..height as usize {
                let row = &bits[y * source_stride..(y + 1) * source_stride];
                padded.extend_from_slice(row);
                padded.resize((y + 1) * target_stride, 0);
            }
            let mut bmi = [0u8; 40 + 8];
            bmi[0..4].copy_from_slice(&40u32.to_le_bytes());
            bmi[4..8].copy_from_slice(&(width as i32).to_le_bytes());
            bmi[8..12].copy_from_slice(&(-(height as i32)).to_le_bytes());
            bmi[12..14].copy_from_slice(&1u16.to_le_bytes());
            bmi[14..16].copy_from_slice(&1u16.to_le_bytes());
            bmi[16..20].copy_from_slice(&0u32.to_le_bytes());
            bmi[20..24].copy_from_slice(&((target_stride * height as usize) as u32).to_le_bytes());
            bmi[24..28].copy_from_slice(&2835i32.to_le_bytes());
            bmi[28..32].copy_from_slice(&2835i32.to_le_bytes());
            bmi[32..36].copy_from_slice(&2u32.to_le_bytes());
            bmi[36..40].copy_from_slice(&2u32.to_le_bytes());
            bmi[40..44].copy_from_slice(&[0xFF, 0xFF, 0xFF, 0]);
            bmi[44..48].copy_from_slice(&[0x00, 0x00, 0x00, 0]);

            let dpx = unsafe { GetDeviceCaps(hdc, LOGPIXELSX) }.max(1) as f64;
            let dpy = unsafe { GetDeviceCaps(hdc, LOGPIXELSY) }.max(1) as f64;
            let offx = unsafe { GetDeviceCaps(hdc, PHYSICALOFFSETX) };
            let offy = unsafe { GetDeviceCaps(hdc, PHYSICALOFFSETY) };
            let dest_w = (width as f64 * dpx / dpi).round().max(1.0) as i32;
            let dest_h = (height as f64 * dpy / dpi).round().max(1.0) as i32;
            unsafe { SetStretchBltMode(hdc, 3) };
            for _ in 0..copies.max(1) {
                if unsafe { StartPage(hdc) } <= 0 {
                    unsafe { AbortDoc(hdc) };
                    return Err(PrintError::Printer(format!(
                        "StartPage failed: {}",
                        io::Error::last_os_error()
                    )));
                }
                let ok = unsafe {
                    StretchDIBits(
                        hdc,
                        -offx,
                        -offy,
                        dest_w,
                        dest_h,
                        0,
                        0,
                        width as i32,
                        height as i32,
                        padded.as_ptr() as *const c_void,
                        bmi.as_ptr() as *const c_void,
                        0,
                        SRCCOPY,
                    )
                };
                unsafe { EndPage(hdc) };
                if ok <= 0 {
                    unsafe { AbortDoc(hdc) };
                    return Err(PrintError::Printer(format!(
                        "StretchDIBits failed: {}",
                        io::Error::last_os_error()
                    )));
                }
                pages += 1;
            }
            if unsafe { EndDoc(hdc) } <= 0 {
                return Err(PrintError::Printer(format!(
                    "EndDoc failed: {}",
                    io::Error::last_os_error()
                )));
            }
            Ok(pages)
        })();
        unsafe { DeleteDC(hdc) };
        output
    })();
    unsafe { ClosePrinter(handle) };
    result
}

#[cfg(not(windows))]
pub fn print_gdi(
    _printer: &str,
    _width: u32,
    _height: u32,
    _bits: &[u8],
    _width_mm: f64,
    _height_mm: f64,
    _dpi: f64,
    _copies: u32,
    _job_name: &str,
) -> Result<u32, PrintError> {
    Err(PrintError::Printer(
        "GDI printing is only available on Windows".to_string(),
    ))
}

/// A Windows printer queue entry.
#[derive(Debug, Clone)]
pub struct PrinterInfo {
    pub name: String,
    pub driver: String,
    pub port: String,
}

/// Enumerate local and connected Windows printer queues.
#[cfg(windows)]
pub fn list_printers() -> Result<Vec<PrinterInfo>, PrintError> {
    use std::ffi::c_void;
    use std::ptr;

    #[repr(C)]
    struct PrinterInfo2W {
        p_server_name: *const u16,
        p_printer_name: *const u16,
        p_share_name: *const u16,
        p_port_name: *const u16,
        p_driver_name: *const u16,
        p_comment: *const u16,
        p_location: *const u16,
        p_dev_mode: *mut c_void,
        p_sep_file: *const u16,
        p_print_processor: *const u16,
        p_datatype: *const u16,
        p_parameters: *const u16,
        p_security_descriptor: *mut c_void,
        attributes: u32,
        priority: u32,
        default_priority: u32,
        start_time: u32,
        until_time: u32,
        status: u32,
        c_jobs: u32,
        average_ppm: u32,
    }

    #[link(name = "winspool")]
    unsafe extern "system" {
        fn EnumPrintersW(
            flags: u32,
            name: *const u16,
            level: u32,
            printer_enum: *mut u8,
            cb_buf: u32,
            pcb_needed: *mut u32,
            pc_returned: *mut u32,
        ) -> i32;
    }

    const PRINTER_ENUM_LOCAL: u32 = 0x2;
    const PRINTER_ENUM_CONNECTIONS: u32 = 0x4;
    let flags = PRINTER_ENUM_LOCAL | PRINTER_ENUM_CONNECTIONS;
    let mut needed = 0u32;
    let mut returned = 0u32;
    unsafe {
        EnumPrintersW(
            flags,
            ptr::null(),
            2,
            ptr::null_mut(),
            0,
            &mut needed,
            &mut returned,
        );
    }
    if needed == 0 {
        return Ok(Vec::new());
    }
    let mut buffer = vec![0u8; needed as usize];
    let ok = unsafe {
        EnumPrintersW(
            flags,
            ptr::null(),
            2,
            buffer.as_mut_ptr(),
            needed,
            &mut needed,
            &mut returned,
        )
    };
    if ok == 0 {
        return Err(PrintError::Printer(format!(
            "EnumPrintersW failed: {}",
            io::Error::last_os_error()
        )));
    }
    let mut out = Vec::with_capacity(returned as usize);
    for i in 0..returned as usize {
        let offset = i * std::mem::size_of::<PrinterInfo2W>();
        if offset + std::mem::size_of::<PrinterInfo2W>() > buffer.len() {
            break;
        }
        let info =
            unsafe { ptr::read_unaligned(buffer.as_ptr().add(offset) as *const PrinterInfo2W) };
        out.push(PrinterInfo {
            name: wide_to_string(info.p_printer_name),
            driver: wide_to_string(info.p_driver_name),
            port: wide_to_string(info.p_port_name),
        });
    }
    Ok(out)
}

#[cfg(windows)]
fn wide_to_string(p: *const u16) -> String {
    if p.is_null() {
        return String::new();
    }
    let mut len = 0usize;
    unsafe {
        while *p.add(len) != 0 {
            len += 1;
        }
        String::from_utf16_lossy(std::slice::from_raw_parts(p, len))
    }
}

#[cfg(not(windows))]
pub fn list_printers() -> Result<Vec<PrinterInfo>, PrintError> {
    Ok(Vec::new())
}
