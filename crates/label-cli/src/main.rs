use calamine::Reader;
use chrono::{DateTime, Local, NaiveDate, NaiveDateTime, TimeZone};
use clap::{Parser, Subcommand};
use image::GenericImageView as _;
use label_barcode::{parse_gs1, validate_gtin14};
use label_btw::{
    BtwFile, BtwStringEncoding, parse_page_size, write_native_document,
    write_native_document_with_template,
};
use label_core::epc::encode_sgtin96;
use label_core::{Document, ResolveContext, Variable, local_now};
use label_print::{
    cancel_job, default_printer, list_jobs, list_printers, print_gdi, send_raw, send_tcp,
};
use label_render::{
    Renderer, render_cpcl, render_cpcl_context, render_dpl, render_dpl_context, render_epl,
    render_epl_context, render_ipl, render_ipl_context, render_mono, render_pdf, render_png,
    render_rgba, render_tspl, render_tspl_context, render_tspl_copies, render_tspl_rfid,
    render_zpl, render_zpl_context, render_zpl_rfid,
};
use label_store::system::{SystemStore, hash_token};
use label_store::{AuditRecord, PrintRecord, Store};
use odbc_api::{ConnectionOptions, Cursor, Environment, ResultSetMetadata, buffers::TextRowSet};

use std::collections::{HashMap, HashSet};
use std::io::{BufRead, BufReader, Read, Write};
use std::net::TcpListener;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::{Duration, SystemTime, UNIX_EPOCH};

#[derive(Parser, Debug)]
#[command(name = "label", version, about = "Pure-Rust label renderer")]
struct Cli {
    #[command(subcommand)]
    command: Command,
}

#[derive(Subcommand, Debug)]
enum StoreCommand {
    /// List labels in the library.
    List,
    /// Save an input label into the library.
    Save {
        input: PathBuf,
        #[arg(long)]
        name: Option<String>,
    },
    /// List saved versions of a label uid.
    Versions { uid: String },
    /// Show print history.
    History,
    /// Show the HTTP render audit log.
    Audit,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Protocol {
    Tspl,
    Zpl,
    Epl,
    Cpcl,
    Ipl,
    Dpl,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
enum Role {
    Viewer,
    Operator,
    Admin,
}

#[derive(Clone, Debug)]
struct TokenRule {
    secret: String,
    role: Role,
    hashed: bool,
}

fn parse_token_rules(specs: &[String]) -> Result<Vec<TokenRule>, Box<dyn std::error::Error>> {
    let mut rules = Vec::with_capacity(specs.len());
    for spec in specs {
        let (role, secret) = match spec.split_once(':') {
            Some((role, secret)) => {
                let role = role_from_name(role.trim()).ok_or_else(|| {
                    format!("unknown role {role:?}; use viewer, operator or admin")
                })?;
                (role, secret.trim())
            }
            None => (Role::Admin, spec.trim()),
        };
        if secret.is_empty() {
            return Err("--token secret must not be empty".into());
        }
        rules.push(TokenRule {
            secret: secret.to_string(),
            role,
            hashed: false,
        });
    }
    Ok(rules)
}

fn authenticate(
    rules: &[TokenRule],
    authorization: Option<&str>,
    fallback_token: Option<&str>,
) -> Option<Role> {
    if rules.is_empty() {
        return Some(Role::Admin);
    }
    let header_token = authorization.and_then(|value| value.strip_prefix("Bearer "));
    let token = header_token.or(fallback_token)?;
    rules
        .iter()
        .find(|rule| {
            if rule.hashed {
                rule.secret == hash_token(token)
            } else {
                rule.secret == token
            }
        })
        .map(|rule| rule.role)
}

fn role_from_name(value: &str) -> Option<Role> {
    match value.trim().to_ascii_lowercase().as_str() {
        "viewer" => Some(Role::Viewer),
        "operator" => Some(Role::Operator),
        "admin" => Some(Role::Admin),
        _ => None,
    }
}

fn require_role(
    rules: &[TokenRule],
    required: Role,
    authorization: Option<&str>,
    fallback_token: Option<&str>,
) -> Result<(), (u16, String)> {
    match authenticate(rules, authorization, fallback_token) {
        None => Err((401, "unauthorized".to_string())),
        Some(role) if role < required => Err((403, "forbidden".to_string())),
        Some(_) => Ok(()),
    }
}

impl Protocol {
    fn name(self) -> &'static str {
        match self {
            Self::Tspl => "tspl",
            Self::Zpl => "zpl",
            Self::Epl => "epl",
            Self::Cpcl => "cpcl",
            Self::Ipl => "ipl",
            Self::Dpl => "dpl",
        }
    }

    fn extension(self) -> &'static str {
        self.name()
    }
}

fn protocol_from_name(value: &str) -> Result<Protocol, Box<dyn std::error::Error>> {
    match value.trim().to_ascii_lowercase().as_str() {
        "tspl" => Ok(Protocol::Tspl),
        "zpl" => Ok(Protocol::Zpl),
        "epl" | "epl2" => Ok(Protocol::Epl),
        "cpcl" => Ok(Protocol::Cpcl),
        "ipl" | "ipl2" => Ok(Protocol::Ipl),
        "dpl" | "dpl2" => Ok(Protocol::Dpl),
        other => {
            Err(format!("unknown protocol {other:?}; use tspl, zpl, epl, cpcl, ipl or dpl").into())
        }
    }
}

fn detect_protocol(printer: Option<&str>) -> Protocol {
    let Some(name) = printer else {
        return Protocol::Tspl;
    };
    let lower = name.to_ascii_lowercase();
    if lower.contains("zebra") {
        if lower.contains("ql") || lower.contains("mobile") || lower.contains("cameo") {
            Protocol::Cpcl
        } else {
            Protocol::Zpl
        }
    } else if lower.contains("argox")
        || lower.contains("godex")
        || lower.contains("sato")
        || lower.contains("citizen")
    {
        Protocol::Epl
    } else if lower.contains("intermec") {
        Protocol::Ipl
    } else if lower.contains("datamax") || lower.contains("honeywell") {
        Protocol::Dpl
    } else {
        Protocol::Tspl
    }
}

#[derive(Subcommand, Debug)]
enum Command {
    /// Render a label document to PNG, PDF and native printer jobs.
    Render {
        /// Input label JSON (the same schema as LabelPrint Studio .lbl).
        input: PathBuf,
        /// Override or add a document variable as name=value; repeatable.
        #[arg(long = "set")]
        set: Vec<String>,
        /// Master page JSON rendered behind this label.
        #[arg(long)]
        master: Option<PathBuf>,
        /// Output PNG path.
        #[arg(long)]
        png: Option<PathBuf>,
        /// Output PDF path.
        #[arg(long)]
        pdf: Option<PathBuf>,
        /// Output TSPL job bytes path.
        #[arg(long)]
        tspl: Option<PathBuf>,
        /// Output ZPL (Zebra) job bytes path.
        #[arg(long)]
        zpl: Option<PathBuf>,
        /// Output EPL2 (Eltron) job bytes path.
        #[arg(long)]
        epl: Option<PathBuf>,
        /// Output CPCL (Zebra mobile) job bytes path.
        #[arg(long)]
        cpcl: Option<PathBuf>,
        /// Output IPL (Intermec) job bytes path.
        #[arg(long)]
        ipl: Option<PathBuf>,
        /// Output DPL (Datamax) job bytes path.
        #[arg(long)]
        dpl: Option<PathBuf>,
        /// EPC hex written with `^RFW,H`; requires --zpl and a single label.
        #[arg(long)]
        rfid: Option<String>,
        /// Render one PNG per row of a CSV file using its column names as variables.
        #[arg(long)]
        csv: Option<PathBuf>,
        /// Render one PNG per row of the first worksheet of an Excel file.
        #[arg(long)]
        xlsx: Option<PathBuf>,
        /// Excel worksheet index (0-based) or name; requires --xlsx.
        #[arg(long)]
        sheet: Option<String>,
        /// Render one PNG per row of a SQLite table.
        #[arg(long)]
        sqlite: Option<PathBuf>,
        /// Render one PNG per row of an ODBC query.
        #[arg(long)]
        odbc: Option<String>,
        /// Render one PNG per record of an XML file; child tags become variables.
        #[arg(long)]
        xml: Option<PathBuf>,
        /// Record element name for --xml (default: most frequent repeated element).
        #[arg(long)]
        xml_record: Option<String>,
        /// SQLite table name (default: labels).
        #[arg(long, default_value = "labels")]
        table: String,
        /// Custom SQLite SELECT (overrides --table); requires --sqlite.
        #[arg(long)]
        query: Option<String>,
        /// Directory for the PNGs produced by `--csv` / `--xlsx` / `--sqlite`.
        #[arg(long)]
        out_dir: Option<PathBuf>,
        /// First serial number injected as {SERIAL} for batch rows.
        #[arg(long)]
        serial_start: Option<i64>,
        /// Serial number step per row.
        #[arg(long, default_value_t = 1)]
        serial_step: i64,
        /// Variable name used for the serial number.
        #[arg(long, default_value = "SERIAL")]
        serial_field: String,
        /// Printer resolution in dots per inch.
        #[arg(long, default_value_t = 203.0)]
        dpi: f64,
        /// Gap between labels in millimetres for the TSPL header.
        #[arg(long, default_value_t = 2.0)]
        gap: f64,
        /// TSPL print speed.
        #[arg(long, default_value_t = 4.0)]
        speed: f64,
        /// TSPL darkness.
        #[arg(long, default_value_t = 8)]
        density: i32,
    },
    /// Send a label job to a Windows queue or a network printer.
    Print {
        input: PathBuf,
        /// Override or add a document variable as name=value; repeatable.
        #[arg(long = "set")]
        set: Vec<String>,
        /// Master page JSON rendered behind this label.
        #[arg(long)]
        master: Option<PathBuf>,
        /// Windows printer queue name; defaults to the Windows default printer.
        #[arg(long)]
        printer: Option<String>,
        /// Network printer host; when set, TCP is used instead of the spooler.
        #[arg(long)]
        host: Option<String>,
        #[arg(long, default_value_t = 9100)]
        port: u16,
        #[arg(long, default_value_t = 203.0)]
        dpi: f64,
        #[arg(long, default_value_t = 2.0)]
        gap: f64,
        #[arg(long, default_value_t = 4.0)]
        speed: f64,
        #[arg(long, default_value_t = 8)]
        density: i32,
        /// Use the Windows printer driver (GDI) instead of a TSPL RAW job.
        #[arg(long)]
        driver: bool,
        /// Print one job per CSV row (variable-data batch, RAW TSPL/ZPL only).
        #[arg(long)]
        csv: Option<PathBuf>,
        /// Print one job per Excel worksheet row (RAW only).
        #[arg(long)]
        xlsx: Option<PathBuf>,
        /// Worksheet index or name; requires --xlsx.
        #[arg(long)]
        sheet: Option<String>,
        /// Print one job per SQLite query row (RAW only).
        #[arg(long)]
        sqlite: Option<PathBuf>,
        /// Print one job per XML record (RAW only).
        #[arg(long)]
        xml: Option<PathBuf>,
        /// Record element name for --xml (default: most frequent repeated element).
        #[arg(long)]
        xml_record: Option<String>,
        /// SQLite table when --query is not given.
        #[arg(long, default_value = "labels")]
        table: String,
        /// Custom SQLite SELECT; requires --sqlite.
        #[arg(long)]
        query: Option<String>,
        /// First serial number injected as {SERIAL} for batch rows.
        #[arg(long)]
        serial_start: Option<i64>,
        /// Serial number step per row.
        #[arg(long, default_value_t = 1)]
        serial_step: i64,
        /// Variable name used for the serial number.
        #[arg(long, default_value = "SERIAL")]
        serial_field: String,
        /// With --csv, write jobs to files instead of sending them.
        #[arg(long)]
        dry_run: bool,
        /// Directory for --dry-run job files.
        #[arg(long)]
        out_dir: Option<PathBuf>,
        /// Raw protocol: tspl, zpl, epl, cpcl, ipl or dpl. Auto-detected from the queue name.
        #[arg(long)]
        protocol: Option<String>,
        /// EPC hex written with `^RFW,H`; requires ZPL and a single label.
        #[arg(long)]
        rfid: Option<String>,
        /// Number of copies per label.
        #[arg(long, default_value_t = 1)]
        copies: u32,
    },
    /// List Windows printer queues.
    Printers,
    /// List queued jobs on a printer.
    Queue {
        #[arg(long)]
        printer: Option<String>,
        /// Keep polling and print the queue again whenever a job changes.
        #[arg(long)]
        watch: bool,
        #[arg(long, default_value_t = 1)]
        interval: u64,
    },
    /// Cancel a queued job by id.
    Cancel {
        job_id: u32,
        #[arg(long)]
        printer: Option<String>,
    },
    /// Reprint an entry from print history (1 = most recent).
    Reprint {
        /// History index counted backwards from the newest record.
        index: Option<usize>,
        #[arg(long, default_value = "data")]
        root: PathBuf,
        #[arg(long)]
        printer: Option<String>,
        #[arg(long)]
        host: Option<String>,
        #[arg(long, default_value_t = 9100)]
        port: u16,
        /// Override saved copies.
        #[arg(long)]
        copies: Option<u32>,
        /// Raw protocol: tspl, zpl, epl, cpcl, ipl or dpl; defaults to the saved protocol.
        #[arg(long)]
        protocol: Option<String>,
        /// Override saved resolution.
        #[arg(long)]
        dpi: Option<f64>,
        #[arg(long, default_value_t = 2.0)]
        gap: f64,
        #[arg(long, default_value_t = 4.0)]
        speed: f64,
        #[arg(long, default_value_t = 8)]
        density: i32,
        /// Use the Windows printer driver instead of a RAW job.
        #[arg(long)]
        driver: bool,
        /// Write the job to a file instead of sending it.
        #[arg(long)]
        dry_run: bool,
        /// Directory for --dry-run job files.
        #[arg(long, default_value = "out/reprint")]
        out_dir: PathBuf,
    },
    /// Validate GS1 UDI data (GTIN + date + lot/serial).
    Udi { data: String },
    /// Label library, versions and print history.
    Store {
        #[arg(long, default_value = "data")]
        root: PathBuf,
        #[command(subcommand)]
        command: StoreCommand,
    },
    /// Parse and validate GS1 Application Identifier data.
    Gs1 { data: String },
    /// Encode a GTIN-14 into an SGTIN-96 EPC.
    Epc {
        gtin: String,
        #[arg(long)]
        company_prefix: String,
        #[arg(long)]
        serial: u64,
        #[arg(long, default_value_t = 3)]
        filter: u8,
    },
    /// Resolve {placeholders} in a text snippet.
    Expr {
        text: String,
        /// Variable as name=value; repeat for multiple variables.
        #[arg(long = "set")]
        set: Vec<String>,
        /// Zero-based batch row used by {COUNTER}.
        #[arg(long, default_value_t = 0)]
        row: usize,
        /// Override the clock (RFC3339 or "yyyy-MM-dd HH:mm:ss").
        #[arg(long)]
        now: Option<String>,
    },
    /// Print basic document information.
    Inspect { input: PathBuf },
    /// BarTender `.btw` container tools.
    Btw {
        #[command(subcommand)]
        command: BtwCommand,
    },
    /// Print a BarTender BTXML script (Format/PrintSetup/NamedSubString subset).
    Btxml {
        input: PathBuf,
        /// Override the printer from <PrintSetup><Printer>.
        #[arg(long)]
        printer: Option<String>,
        /// Raw protocol; auto-detected from the queue name.
        #[arg(long)]
        protocol: Option<String>,
        #[arg(long, default_value_t = 203.0)]
        dpi: f64,
        /// Override copies from <IdenticalCopiesOfLabel>.
        #[arg(long)]
        copies: Option<u32>,
        /// Write jobs to files instead of sending them.
        #[arg(long)]
        dry_run: bool,
        #[arg(long, default_value = "out/btxml")]
        out_dir: PathBuf,
    },
    /// Serve a local HTTP/JSON rendering API.
    Serve {
        #[arg(long, default_value = "127.0.0.1")]
        host: String,
        #[arg(long, default_value_t = 7780)]
        port: u16,
        /// Fallback template when a request omits "template".
        #[arg(long)]
        template: Option<PathBuf>,
        /// Bearer token with role: `ROLE:TOKEN` (viewer, operator, admin).
        /// Repeat for multiple tokens. A plain value is treated as an admin token.
        #[arg(long = "token", value_name = "ROLE:TOKEN")]
        tokens: Vec<String>,
        /// PEM certificate chain for HTTPS.
        #[arg(long, value_name = "PEM", requires = "tls_key")]
        tls_cert: Option<PathBuf>,
        /// PEM private key for HTTPS.
        #[arg(long, value_name = "PEM", requires = "tls_cert")]
        tls_key: Option<PathBuf>,
        /// Library root exposed by the portal and used for audit records.
        #[arg(long, default_value = "data")]
        root: PathBuf,
    },
    /// Watch a folder and render new CSV/XLSX/XML files with a template.
    Watch {
        #[arg(long)]
        dir: PathBuf,
        #[arg(long)]
        template: PathBuf,
        /// Root directory for per-file PNG output.
        #[arg(long, default_value = "out/watch")]
        out_dir: PathBuf,
        #[arg(long, default_value_t = 203.0)]
        dpi: f64,
        /// Process existing files once and exit.
        #[arg(long)]
        once: bool,
        /// Poll interval in seconds.
        #[arg(long, default_value_t = 1)]
        interval: u64,
        /// Send jobs to this Windows printer instead of rendering PNGs.
        #[arg(long)]
        printer: Option<String>,
        /// Raw protocol tspl, zpl, epl, cpcl, ipl or dpl; auto-detected from the queue name.
        #[arg(long)]
        protocol: Option<String>,
        #[arg(long, default_value_t = 1)]
        copies: u32,
        /// Write TSPL/ZPL jobs to out_dir instead of sending.
        #[arg(long)]
        dry_run: bool,
    },
}

#[derive(Subcommand, Debug)]
enum BtwCommand {
    /// Show container, preview and mask information.
    Inspect { input: PathBuf },
    /// Show printable strings and named substrings recovered from the object model.
    Objects {
        input: PathBuf,
        /// Print the full model as JSON.
        #[arg(long)]
        json: bool,
        /// Only top-level Text/Barcode design objects.
        #[arg(long)]
        design: bool,
        /// Maximum strings printed in text mode.
        #[arg(long, default_value_t = 40)]
        limit: usize,
    },
    /// Extract prefix, previews and the decompressed container.
    Extract {
        input: PathBuf,
        #[arg(long, default_value = "out/btw")]
        out_dir: PathBuf,
    },
    /// Export a document as a preview-backed or native BarTender container.
    Export {
        input: PathBuf,
        #[arg(short, long)]
        output: PathBuf,
        #[arg(long, default_value_t = 203.0)]
        dpi: f64,
        /// Export native MFC Text + Code128 objects.
        #[arg(long)]
        native: bool,
        /// Native MFC template with enough Text/BcC128 slots.
        #[arg(long)]
        template: Option<PathBuf>,
    },
    /// Import a BTW file as a flat preview or as editable text/barcode objects.
    Import {
        input: PathBuf,
        /// Page size in millimetres, e.g. 78x130. Defaults to the PNG pHYs
        /// metadata, then to the preview pixel size at --dpi.
        #[arg(long)]
        size: Option<String>,
        #[arg(long, default_value_t = 203.0)]
        dpi: f64,
        /// Import native top-level Text/Barcode objects instead of the preview.
        #[arg(long)]
        objects: bool,
        #[arg(short, long)]
        output: PathBuf,
    },
}

fn main() -> Result<(), Box<dyn std::error::Error>> {
    // Clap's generated debug-build command tree is large enough to exhaust the
    // default 1 MiB Windows main-thread stack; run it on a roomier thread.
    let result = std::thread::Builder::new()
        .name("label-cli".to_string())
        .stack_size(16 * 1024 * 1024)
        .spawn(|| run().map_err(|err| err.to_string()))?
        .join()
        .map_err(|_| "label CLI thread panicked")?;
    result.map_err(|err| -> Box<dyn std::error::Error> { err.into() })
}

fn run() -> Result<(), Box<dyn std::error::Error>> {
    let cli = Cli::parse();
    match cli.command {
        Command::Render {
            input,
            set,
            master,
            png,
            pdf,
            tspl,
            zpl,
            epl,
            cpcl,
            ipl,
            dpl,
            rfid,
            csv,
            xlsx,
            sheet,
            sqlite,
            odbc,
            xml,
            xml_record,
            table,
            query,
            out_dir,
            serial_start,
            serial_step,
            serial_field,
            dpi,
            gap,
            speed,
            density,
        } => {
            let mut doc = Document::load(&input)?;
            apply_sets(&mut doc, &set)?;
            if let Some(master_path) = master {
                let master_doc = Document::load(&master_path)?;
                doc = doc.merge_master(&master_doc)?;
            }
            if rfid.is_some() && zpl.is_none() && tspl.is_none() {
                return Err("--rfid requires --zpl or --tspl".into());
            }
            if rfid.is_some()
                && (csv.is_some()
                    || xlsx.is_some()
                    || sqlite.is_some()
                    || odbc.is_some()
                    || xml.is_some())
            {
                return Err("--rfid supports single-label ZPL/TSPL only".into());
            }
            if let Some(epc) = &rfid {
                validate_epc(epc)?;
            }
            if sheet.is_some() && xlsx.is_none() {
                return Err("--sheet requires --xlsx".into());
            }
            if query.is_some() && sqlite.is_none() && odbc.is_none() {
                return Err("--query requires --sqlite or --odbc".into());
            }
            if xml_record.is_some() && xml.is_none() {
                return Err("--xml-record requires --xml".into());
            }
            if sqlite.is_some() && odbc.is_some() {
                return Err("use only one of --sqlite, --odbc".into());
            }
            if odbc.is_some() && query.is_none() {
                return Err("--odbc requires --query".into());
            }
            let batch_dir = out_dir
                .clone()
                .unwrap_or_else(|| PathBuf::from("out/batch"));
            let mut renderer = Renderer::new();
            let now = local_now();
            if let Some(csv_path) = csv {
                let out_dir = &batch_dir;
                std::fs::create_dir_all(out_dir)?;
                let rows = read_csv_rows(&csv_path)?;
                let count = rows.len();
                for (index, mut values) in rows.into_iter().enumerate() {
                    inject_serial(&mut values, index, serial_start, serial_step, &serial_field);
                    let ctx = ResolveContext::at(&values, index, now);
                    let rgba = renderer.render_context(&doc, dpi, &ctx)?;
                    let path = out_dir.join(format!("{:04}.png", index + 1));
                    rgba.save(&path)?;
                }
                println!("csv: {count} page(s) -> {}", out_dir.display());
            }
            if let Some(xlsx_path) = xlsx {
                let out_dir = &batch_dir;
                std::fs::create_dir_all(out_dir)?;
                let rows = read_xlsx_rows(&xlsx_path, sheet.as_deref())?;
                let count = rows.len();
                for (index, mut values) in rows.into_iter().enumerate() {
                    inject_serial(&mut values, index, serial_start, serial_step, &serial_field);
                    let ctx = ResolveContext::at(&values, index, now);
                    let rgba = renderer.render_context(&doc, dpi, &ctx)?;
                    let path = out_dir.join(format!("{:04}.png", index + 1));
                    rgba.save(&path)?;
                }
                println!("xlsx: {count} page(s) -> {}", out_dir.display());
            }
            if let Some(db_path) = sqlite {
                let out_dir = &batch_dir;
                std::fs::create_dir_all(out_dir)?;
                let rows = read_sqlite_rows(&db_path, &table, query.as_deref())?;
                let count = rows.len();
                for (index, mut values) in rows.into_iter().enumerate() {
                    inject_serial(&mut values, index, serial_start, serial_step, &serial_field);
                    let ctx = ResolveContext::at(&values, index, now);
                    let rgba = renderer.render_context(&doc, dpi, &ctx)?;
                    let path = out_dir.join(format!("{:04}.png", index + 1));
                    rgba.save(&path)?;
                }
                println!("sqlite: {count} page(s) -> {}", out_dir.display());
            }
            if let Some(connection) = odbc {
                let out_dir = &batch_dir;
                std::fs::create_dir_all(out_dir)?;
                let sql = query.as_deref().ok_or("--odbc requires --query")?;
                let rows = read_odbc_rows(&connection, sql)?;
                let count = rows.len();
                for (index, mut values) in rows.into_iter().enumerate() {
                    inject_serial(&mut values, index, serial_start, serial_step, &serial_field);
                    let ctx = ResolveContext::at(&values, index, now);
                    let rgba = renderer.render_context(&doc, dpi, &ctx)?;
                    let path = out_dir.join(format!("{:04}.png", index + 1));
                    rgba.save(&path)?;
                }
                println!("odbc: {count} page(s) -> {}", out_dir.display());
            }
            if let Some(xml_path) = xml {
                let out_dir = &batch_dir;
                std::fs::create_dir_all(out_dir)?;
                let rows = read_xml_rows(&xml_path, xml_record.as_deref())?;
                let count = rows.len();
                for (index, mut values) in rows.into_iter().enumerate() {
                    inject_serial(&mut values, index, serial_start, serial_step, &serial_field);
                    let ctx = ResolveContext::at(&values, index, now);
                    let rgba = renderer.render_context(&doc, dpi, &ctx)?;
                    let path = out_dir.join(format!("{:04}.png", index + 1));
                    rgba.save(&path)?;
                }
                println!("xml: {count} page(s) -> {}", out_dir.display());
            }
            if let Some(path) = png {
                render_png(&doc, dpi, &path)?;
                println!(
                    "png: {} ({}x{} px @ {} dpi)",
                    path.display(),
                    doc.width_px(dpi),
                    doc.height_px(dpi),
                    dpi
                );
            }
            if let Some(path) = pdf {
                render_pdf(&doc, dpi, &path)?;
                println!(
                    "pdf: {} ({:.2}x{:.2} mm)",
                    path.display(),
                    doc.page.w,
                    doc.page.h
                );
            }
            if let Some(path) = tspl {
                let bytes = if let Some(epc) = rfid.as_deref() {
                    render_tspl_rfid(&doc, dpi, gap, speed, density, 1, epc)?
                } else {
                    render_tspl(&doc, dpi, gap, speed, density)?
                };
                std::fs::write(&path, &bytes)?;
                println!("tspl: {} ({} bytes)", path.display(), bytes.len());
            }
            if let Some(path) = zpl {
                let bytes = if let Some(epc) = rfid.as_deref() {
                    render_zpl_rfid(&doc, dpi, 1, epc)?
                } else {
                    render_zpl(&doc, dpi, 1)?
                };
                std::fs::write(&path, &bytes)?;
                println!("zpl: {} ({} bytes)", path.display(), bytes.len());
            }
            if let Some(path) = epl {
                let bytes = render_epl(&doc, dpi, gap, speed, density, 1)?;
                std::fs::write(&path, &bytes)?;
                println!("epl: {} ({} bytes)", path.display(), bytes.len());
            }
            if let Some(path) = cpcl {
                let bytes = render_cpcl(&doc, dpi, 1)?;
                std::fs::write(&path, &bytes)?;
                println!("cpcl: {} ({} bytes)", path.display(), bytes.len());
            }
            if let Some(path) = ipl {
                let bytes = render_ipl(&doc, dpi, 1)?;
                std::fs::write(&path, &bytes)?;
                println!("ipl: {} ({} bytes)", path.display(), bytes.len());
            }
            if let Some(path) = dpl {
                let bytes = render_dpl(&doc, dpi, speed, density, 1)?;
                std::fs::write(&path, &bytes)?;
                println!("dpl: {} ({} bytes)", path.display(), bytes.len());
            }
        }
        Command::Print {
            input,
            set,
            master,
            printer,
            host,
            port,
            dpi,
            gap,
            speed,
            density,
            driver,
            csv,
            xlsx,
            sheet,
            sqlite,
            xml,
            xml_record,
            table,
            query,
            serial_start,
            serial_step,
            serial_field,
            dry_run,
            out_dir,
            protocol,
            rfid,
            copies,
        } => {
            let mut doc = Document::load(&input)?;
            apply_sets(&mut doc, &set)?;
            if let Some(master_path) = master {
                let master_doc = Document::load(&master_path)?;
                doc = doc.merge_master(&master_doc)?;
            }
            if xml_record.is_some() && xml.is_none() {
                return Err("--xml-record requires --xml".into());
            }
            let source_count = csv.is_some() as u8
                + xlsx.is_some() as u8
                + sqlite.is_some() as u8
                + xml.is_some() as u8;
            if source_count > 1 {
                return Err("use only one of --csv, --xlsx, --sqlite, --xml".into());
            }
            if sheet.is_some() && xlsx.is_none() {
                return Err("--sheet requires --xlsx".into());
            }
            if query.is_some() && sqlite.is_none() {
                return Err("--query requires --sqlite".into());
            }
            if driver {
                if source_count > 0 {
                    return Err(
                        "--csv/--xlsx/--sqlite/--xml batch printing needs a RAW protocol; drop --driver"
                            .into(),
                    );
                }
                let name = printer
                    .or_else(default_printer)
                    .ok_or("no printer given and no Windows default printer")?;
                let mono = render_mono(&doc, dpi)?;
                let pages = print_gdi(
                    &name,
                    mono.width,
                    mono.height,
                    &mono.data,
                    doc.page.w,
                    doc.page.h,
                    dpi,
                    copies,
                    &doc.name,
                )?;
                println!("sent {pages} page(s) to {name} through the Windows driver");
                record_print(&doc, copies, &name, &input, "gdi");
                return Ok(());
            }
            let raw_protocol = match protocol.as_deref() {
                Some(value) => protocol_from_name(value)?,
                None => detect_protocol(printer.as_deref()),
            };
            if rfid.is_some() && !matches!(raw_protocol, Protocol::Zpl | Protocol::Tspl) {
                return Err("--rfid requires --protocol zpl/tspl or a matching queue".into());
            }
            if rfid.is_some() && source_count > 0 {
                return Err("--rfid supports single-label ZPL/TSPL only".into());
            }
            if let Some(epc) = &rfid {
                validate_epc(epc)?;
            }
            if source_count > 0 {
                let out_dir = out_dir.unwrap_or_else(|| PathBuf::from("out/jobs"));
                if dry_run {
                    std::fs::create_dir_all(&out_dir)?;
                }
                let printer_name = if dry_run || host.is_some() {
                    None
                } else {
                    Some(
                        printer
                            .clone()
                            .or_else(pick_label_printer)
                            .ok_or("no label printer found; pass --printer")?,
                    )
                };
                let rows = if let Some(path) = &csv {
                    read_csv_rows(path)?
                } else if let Some(path) = &xlsx {
                    read_xlsx_rows(path, sheet.as_deref())?
                } else if let Some(path) = &sqlite {
                    read_sqlite_rows(path, &table, query.as_deref())?
                } else if let Some(path) = &xml {
                    read_xml_rows(path, xml_record.as_deref())?
                } else {
                    unreachable!()
                };
                let now = local_now();
                let count = rows.len();
                let target = match (&host, &printer_name) {
                    (Some(host), _) => format!("{host}:{port}"),
                    (_, Some(name)) => name.clone(),
                    _ => "dry-run".to_string(),
                };
                for (index, mut values) in rows.into_iter().enumerate() {
                    inject_serial(&mut values, index, serial_start, serial_step, &serial_field);
                    let ctx = ResolveContext::at(&values, index, now);
                    let bytes = render_job_context(
                        &doc,
                        dpi,
                        gap,
                        speed,
                        density,
                        copies,
                        &ctx,
                        raw_protocol,
                    )?;
                    if dry_run {
                        let path =
                            out_dir.join(format!("{:04}.{}", index + 1, raw_protocol.extension()));
                        std::fs::write(&path, &bytes)?;
                    } else if let Some(host) = &host {
                        send_tcp(host, port, &bytes)?;
                        record_print_at(
                            Path::new("data"),
                            &doc,
                            copies,
                            &target,
                            &input,
                            raw_protocol.name(),
                            Some(&values),
                        );
                    } else if let Some(name) = &printer_name {
                        send_raw(name, &bytes, &doc.name)?;
                        record_print_at(
                            Path::new("data"),
                            &doc,
                            copies,
                            &target,
                            &input,
                            raw_protocol.name(),
                            Some(&values),
                        );
                    }
                }
                if !dry_run {
                    println!(
                        "batch: {count} {} job(s) -> {target}",
                        raw_protocol.name().to_ascii_uppercase()
                    );
                } else {
                    println!(
                        "batch: {count} {} job(s) -> {}",
                        raw_protocol.name().to_ascii_uppercase(),
                        out_dir.display()
                    );
                }
                return Ok(());
            }
            let bytes = match (raw_protocol, rfid.as_deref()) {
                (Protocol::Zpl, Some(epc)) => render_zpl_rfid(&doc, dpi, copies, epc)?,
                (Protocol::Tspl, Some(epc)) => {
                    render_tspl_rfid(&doc, dpi, gap, speed, density, copies, epc)?
                }
                _ => render_job(&doc, dpi, gap, speed, density, copies, raw_protocol)?,
            };
            if let Some(host) = host {
                let n = send_tcp(&host, port, &bytes)?;
                println!("sent {n} bytes to {host}:{port}");
                record_print(
                    &doc,
                    copies,
                    &format!("{host}:{port}"),
                    &input,
                    raw_protocol.name(),
                );
            } else {
                let name = printer
                    .or_else(|| {
                        list_printers().ok().and_then(|printers| {
                            printers
                                .into_iter()
                                .find(|p| {
                                    let lower = p.name.to_ascii_lowercase();
                                    lower.contains("xprinter")
                                        || lower.contains("tsc")
                                        || lower.contains("zebra")
                                        || lower.contains("label")
                                })
                                .map(|p| p.name)
                        })
                    })
                    .ok_or("no TSPL label printer found; pass --printer")?;
                let n = send_raw(&name, &bytes, &doc.name)?;
                println!("sent {n} bytes to {name}");
                record_print(&doc, copies, &name, &input, raw_protocol.name());
            }
        }
        Command::Store { root, command } => {
            let store = Store::new(&root)?;
            match command {
                StoreCommand::List => {
                    for entry in store.list_labels()? {
                        println!("{}\t{}\t{}", entry.name, entry.uid, entry.path);
                    }
                }
                StoreCommand::Save { input, name } => {
                    let doc = Document::load(&input)?;
                    let entry = store.save_label(&doc, name.as_deref())?;
                    println!("saved {}\t{}\t{}", entry.name, entry.uid, entry.path);
                }
                StoreCommand::Versions { uid } => {
                    for version in store.versions(&uid)? {
                        println!("{}\t{}\t{}", version.id, version.saved, version.path);
                    }
                }
                StoreCommand::History => {
                    for record in store.history()? {
                        println!(
                            "{}\t{}\t{}\t{}\t{}\t{}\t{}\t{}",
                            record.timestamp,
                            record.label,
                            record.uid,
                            record.copies,
                            record.printer,
                            record.status,
                            record.protocol,
                            record.source
                        );
                    }
                }
                StoreCommand::Audit => {
                    for record in store.audit()? {
                        println!(
                            "{}\t{}\t{}\t{}\t{}\t{}\t{}\t{}\t{}",
                            record.timestamp,
                            record.remote,
                            record.template,
                            record.format,
                            record.dpi,
                            record.row,
                            record.status,
                            record.bytes,
                            record.error
                        );
                    }
                }
            }
        }
        Command::Printers => {
            let default = default_printer();
            for printer in list_printers()? {
                let mark = if default.as_deref() == Some(printer.name.as_str()) {
                    "*"
                } else {
                    " "
                };
                println!(
                    "{mark} {}\t{}\t{}",
                    printer.name, printer.driver, printer.port
                );
            }
        }
        Command::Queue {
            printer,
            watch,
            interval,
        } => {
            let name = printer
                .or_else(default_printer)
                .ok_or("no printer given and no Windows default printer")?;
            let mut last_signature: Option<String> = None;
            loop {
                let jobs = list_jobs(&name)?;
                let signature = jobs
                    .iter()
                    .map(|job| {
                        format!(
                            "{}:{}:{}/{}:{}",
                            job.id, job.status, job.pages_printed, job.pages, job.submitted
                        )
                    })
                    .collect::<Vec<_>>()
                    .join("|");
                if last_signature.as_deref() != Some(signature.as_str()) {
                    println!("printer: {name}");
                    if jobs.is_empty() {
                        println!("no queued jobs");
                    }
                    for job in &jobs {
                        println!(
                            "{:>6}\t{}\t{}\t{}/{}\t{}",
                            job.id,
                            job.status,
                            job.document,
                            job.pages_printed,
                            job.pages,
                            job.submitted
                        );
                    }
                    last_signature = Some(signature);
                }
                if !watch {
                    break;
                }
                std::thread::sleep(Duration::from_secs(interval.max(1)));
            }
        }
        Command::Cancel { job_id, printer } => {
            let name = printer
                .or_else(default_printer)
                .ok_or("no printer given and no Windows default printer")?;
            cancel_job(&name, job_id)?;
            println!("cancelled job {job_id} on {name}");
        }
        Command::Reprint {
            index,
            root,
            printer,
            host,
            port,
            copies,
            protocol,
            dpi,
            gap,
            speed,
            density,
            driver,
            dry_run,
            out_dir,
        } => {
            if driver && dry_run {
                return Err("--driver cannot be combined with --dry-run".into());
            }
            let store = Store::new(&root)?;
            let history = store.history()?;
            if history.is_empty() {
                return Err(format!("print history is empty under {}", root.display()).into());
            }
            let index = index.unwrap_or(1);
            if index == 0 || index > history.len() {
                return Err(format!(
                    "history index {index} out of range; {} record(s), 1 = newest",
                    history.len()
                )
                .into());
            }
            let record = &history[history.len() - index];
            let mut doc = store.find_document(record)?;
            for (name, value) in &record.values {
                match doc
                    .variables
                    .iter_mut()
                    .find(|variable| variable.name == *name)
                {
                    Some(variable) => variable.value = value.clone(),
                    None => doc.variables.push(Variable {
                        name: name.clone(),
                        value: value.clone(),
                    }),
                }
            }
            let copies = copies.unwrap_or(record.copies.max(1));
            let dpi = dpi.unwrap_or(203.0);
            println!(
                "reprint {}: {} x{} via {} ({})",
                index, record.label, copies, record.printer, record.status
            );
            if driver {
                let name = printer
                    .or_else(default_printer)
                    .ok_or("no printer given and no Windows default printer")?;
                let mono = render_mono(&doc, dpi)?;
                let pages = print_gdi(
                    &name,
                    mono.width,
                    mono.height,
                    &mono.data,
                    doc.page.w,
                    doc.page.h,
                    dpi,
                    copies,
                    &doc.name,
                )?;
                println!("sent {pages} page(s) to {name} through the Windows driver");
                record_print_at(
                    &root,
                    &doc,
                    copies,
                    &name,
                    Path::new(&record.source),
                    "gdi",
                    Some(&record.values),
                );
                return Ok(());
            }
            let raw_protocol = match protocol.as_deref() {
                Some(value) => protocol_from_name(value)?,
                None => match record.protocol.as_str() {
                    "tspl" => Protocol::Tspl,
                    "zpl" => Protocol::Zpl,
                    "epl" => Protocol::Epl,
                    "cpcl" => Protocol::Cpcl,
                    "ipl" => Protocol::Ipl,
                    "dpl" => Protocol::Dpl,
                    _ => detect_protocol(printer.as_deref()),
                },
            };
            let bytes = render_job(&doc, dpi, gap, speed, density, copies, raw_protocol)?;
            if dry_run {
                std::fs::create_dir_all(&out_dir)?;
                let path = out_dir.join(format!("reprint-{index:04}.{}", raw_protocol.extension()));
                std::fs::write(&path, &bytes)?;
                println!("reprint job: {} ({} bytes)", path.display(), bytes.len());
            } else if let Some(host) = host {
                let n = send_tcp(&host, port, &bytes)?;
                println!("sent {n} bytes to {host}:{port}");
                record_print_at(
                    &root,
                    &doc,
                    copies,
                    &format!("{host}:{port}"),
                    Path::new(&record.source),
                    raw_protocol.name(),
                    Some(&record.values),
                );
            } else {
                let name = printer
                    .or_else(pick_label_printer)
                    .ok_or("no label printer found; pass --printer")?;
                let n = send_raw(&name, &bytes, &doc.name)?;
                println!("sent {n} bytes to {name}");
                record_print_at(
                    &root,
                    &doc,
                    copies,
                    &name,
                    Path::new(&record.source),
                    raw_protocol.name(),
                    Some(&record.values),
                );
            }
        }
        Command::Gs1 { data } => {
            for element in parse_gs1(&data)? {
                let extra = if element.ai == "01" {
                    format!("  gtin14_ok={}", validate_gtin14(&element.value))
                } else {
                    String::new()
                };
                println!("AI {} = {}{}", element.ai, element.value, extra);
            }
        }
        Command::Udi { data } => {
            validate_udi(&data)?;
        }
        Command::Epc {
            gtin,
            company_prefix,
            serial,
            filter,
        } => {
            let tag = encode_sgtin96(&gtin, &company_prefix, serial, filter)?;
            println!("hex: {}", tag.hex);
            println!("uri: {}", tag.uri);
            println!("partition: {}", tag.partition);
            println!("item reference: {}", tag.item_reference);
        }
        Command::Expr {
            text,
            set,
            row,
            now,
        } => {
            let mut values = HashMap::new();
            for pair in set {
                let Some((name, value)) = pair.split_once('=') else {
                    return Err(format!("expected --set name=value, got {pair:?}").into());
                };
                values.insert(name.to_string(), value.to_string());
            }
            let now = match now {
                Some(value) => parse_now(&value)?,
                None => local_now(),
            };
            let ctx = ResolveContext::at(&values, row, now);
            println!("{}", ctx.resolve(&text));
        }
        Command::Serve {
            host,
            port,
            template,
            tokens,
            tls_cert,
            tls_key,
            root,
        } => {
            let token_rules = parse_token_rules(&tokens)?;
            let tls = match (tls_cert, tls_key) {
                (Some(cert), Some(key)) => Some((cert, key)),
                (None, None) => None,
                _ => return Err("--tls-cert and --tls-key must be used together".into()),
            };
            serve(
                &host,
                port,
                template.as_deref(),
                &token_rules,
                tls.as_ref(),
                &root,
            )?;
        }
        Command::Watch {
            dir,
            template,
            out_dir,
            dpi,
            once,
            interval,
            printer,
            protocol,
            copies,
            dry_run,
        } => {
            watch(
                &dir,
                &template,
                &out_dir,
                dpi,
                once,
                interval,
                printer.as_deref(),
                protocol.as_deref(),
                copies,
                dry_run,
            )?;
        }
        Command::Inspect { input } => {
            let doc = Document::load(&input)?;
            println!("name: {}", doc.name);
            println!("page: {:.2} x {:.2} mm", doc.page.w, doc.page.h);
            println!("elements: {}", doc.elements.len());
            for e in &doc.elements {
                let b = e.base();
                println!(
                    "  {:<8} {:>9.2},{:>9.2}  {:>9.2}x{:>9.2}",
                    element_kind(e),
                    b.x,
                    b.y,
                    b.w,
                    b.h
                );
            }
        }
        Command::Btxml {
            input,
            printer,
            protocol,
            dpi,
            copies,
            dry_run,
            out_dir,
        } => {
            run_btxml(
                &input,
                printer.as_deref(),
                protocol.as_deref(),
                dpi,
                copies,
                dry_run,
                &out_dir,
            )?;
        }
        Command::Btw { command } => match command {
            BtwCommand::Inspect { input } => {
                let btw = BtwFile::open(&input)?;
                let size = std::fs::metadata(&input)?.len();
                let (preview_w, preview_h) = btw.preview_dimensions()?;
                let (mask_w, mask_h) = image::load_from_memory(&btw.mask_png)
                    .map(|image| image.dimensions())
                    .unwrap_or((0, 0));
                println!("file: {} ({size} bytes)", input.display());
                println!("prefix: {} bytes", btw.prefix.len());
                println!(
                    "preview: {preview_w}x{preview_h} px, {} bytes",
                    btw.preview_png.len()
                );
                println!("mask: {mask_w}x{mask_h} px, {} bytes", btw.mask_png.len());
                println!(
                    "container: {} bytes {} ({} bytes stored)",
                    btw.container.len(),
                    if btw.container_zlib {
                        "decompressed from zlib"
                    } else {
                        "raw"
                    },
                    btw.container_raw.len()
                );
                if let Some(page) = btw.preview_physical_size() {
                    println!("physical: {:.2} x {:.2} mm (PNG pHYs)", page.0, page.1);
                }
                if let Some(page) = btw.native_page_size() {
                    println!("native page: {:.2} x {:.2} mm", page.0, page.1);
                }
                if let Some(hint) = btw.header_hint() {
                    println!("header: {hint}");
                }
                let model = btw.object_model();
                println!(
                    "object model: {} strings ({} utf16, {} ascii), {} named substrings, {} object sections",
                    model.strings.len(),
                    model.utf16_count(),
                    model.ascii_count(),
                    model.named_substrings.len(),
                    model.objects.len()
                );
            }
            BtwCommand::Objects {
                input,
                json,
                design,
                limit,
            } => {
                let btw = BtwFile::open(&input)?;
                let model = btw.object_model();
                let objects: Vec<&label_btw::BtwObject> = if design {
                    model.top_level_objects()
                } else {
                    model.objects.iter().collect()
                };
                if json {
                    if design {
                        println!("{}", serde_json::to_string_pretty(&objects)?);
                    } else {
                        println!("{}", serde_json::to_string_pretty(&model)?);
                    }
                } else {
                    println!(
                        "object strings: {} (utf16 {}, ascii {}), named substrings: {}, object sections: {}, design objects: {}",
                        model.strings.len(),
                        model.utf16_count(),
                        model.ascii_count(),
                        model.named_substrings.len(),
                        model.objects.len(),
                        objects.len()
                    );
                    for object in objects.iter().take(limit) {
                        let object = *object;
                        let geometry = match (object.x_mm, object.y_mm) {
                            (Some(x), Some(y)) => format!(
                                "({x:.2},{y:.2}) mm rot={} ref={}",
                                object.rotation_deg.unwrap_or(0.0),
                                object.reference_point.as_deref().unwrap_or("?")
                            ),
                            _ => "geometry=?".to_string(),
                        };
                        let size = match (object.width_mm, object.height_mm) {
                            (Some(width), Some(height)) => {
                                format!(" size=({width:.2},{height:.2}) mm")
                            }
                            (Some(width), None) => format!(" width={width:.2} mm"),
                            (None, Some(height)) => format!(" height={height:.2} mm"),
                            _ => String::new(),
                        };
                        println!(
                            "object {:<24} kind={:<24} offset={} values={} {}{}",
                            object.name,
                            object.kind,
                            object.offset,
                            object.values.len(),
                            geometry,
                            size
                        );
                    }
                    for value in model.strings.iter().take(limit) {
                        let encoding = match value.encoding {
                            BtwStringEncoding::Utf16Le => "utf16",
                            BtwStringEncoding::Ascii => "ascii",
                        };
                        println!("{:>8}  {encoding:<5}  {}", value.offset, value.text);
                    }
                    for named in &model.named_substrings {
                        println!("named[{}] {} = {}", named.marker, named.name, named.value);
                    }
                }
            }
            BtwCommand::Extract { input, out_dir } => {
                let btw = BtwFile::open(&input)?;
                std::fs::create_dir_all(&out_dir)?;
                std::fs::write(out_dir.join("prefix.bin"), &btw.prefix)?;
                std::fs::write(out_dir.join("preview.png"), &btw.preview_png)?;
                std::fs::write(out_dir.join("mask.png"), &btw.mask_png)?;
                std::fs::write(out_dir.join("container.bin"), &btw.container)?;
                std::fs::write(out_dir.join("container.raw"), &btw.container_raw)?;
                println!(
                    "extracted {} bytes preview, {} bytes mask, {} bytes container -> {}",
                    btw.preview_png.len(),
                    btw.mask_png.len(),
                    btw.container.len(),
                    out_dir.display()
                );
            }
            BtwCommand::Export {
                input,
                output,
                dpi,
                native,
                template,
            } => {
                let doc = Document::load(&input)?;
                let rgba = render_rgba(&doc, dpi)?;
                let mut preview = std::io::Cursor::new(Vec::new());
                image::DynamicImage::ImageRgba8(rgba.clone())
                    .write_to(&mut preview, image::ImageFormat::Png)?;
                let mask = image::RgbaImage::from_pixel(
                    rgba.width(),
                    rgba.height(),
                    image::Rgba([255, 255, 255, 255]),
                );
                let mut mask_png = std::io::Cursor::new(Vec::new());
                image::DynamicImage::ImageRgba8(mask)
                    .write_to(&mut mask_png, image::ImageFormat::Png)?;
                let preview = preview.into_inner();
                let mask_png = mask_png.into_inner();
                if native {
                    let bytes = if let Some(template) = template {
                        let template_bytes = std::fs::read(template)?;
                        write_native_document_with_template(
                            &template_bytes,
                            &doc,
                            &preview,
                            &mask_png,
                        )?
                    } else {
                        write_native_document(&doc, &preview, &mask_png)?
                    };
                    std::fs::write(&output, bytes)?;
                    println!(
                        "exported native BTW: {} -> {} ({:.2} x {:.2} mm, MFC template)",
                        input.display(),
                        output.display(),
                        doc.page.w,
                        doc.page.h
                    );
                } else {
                    let mut container = b"BTWJSON/1\n".to_vec();
                    container.extend_from_slice(&serde_json::to_vec(&doc)?);
                    BtwFile::write_export(&output, &preview, &mask_png, &container)?;
                    println!(
                        "exported BTW: {} -> {} ({:.2} x {:.2} mm, preview-backed)",
                        input.display(),
                        output.display(),
                        doc.page.w,
                        doc.page.h
                    );
                }
            }
            BtwCommand::Import {
                input,
                size,
                dpi,
                objects,
                output,
            } => {
                let btw = BtwFile::open(&input)?;
                let page = size.as_deref().map(parse_page_size).transpose()?;
                let name = input
                    .file_stem()
                    .and_then(|value| value.to_str())
                    .unwrap_or("Imported BTW")
                    .to_string();
                let doc = if objects {
                    btw.to_document_objects(&name, page, dpi)?
                } else {
                    btw.to_document_preferred(&name, page, dpi)?
                };
                doc.save(&output)?;
                println!(
                    "imported: {} -> {} ({:.2} x {:.2} mm, {} objects)",
                    input.display(),
                    output.display(),
                    doc.page.w,
                    doc.page.h,
                    doc.elements.len()
                );
            }
        },
    }
    Ok(())
}

fn run_btxml(
    input: &Path,
    printer_override: Option<&str>,
    protocol_override: Option<&str>,
    dpi: f64,
    copies_override: Option<u32>,
    dry_run: bool,
    out_dir: &Path,
) -> Result<(), Box<dyn std::error::Error>> {
    let text = std::fs::read_to_string(input)?;
    let xml = roxmltree::Document::parse(&text)?;
    let base = input
        .parent()
        .filter(|path| !path.as_os_str().is_empty())
        .unwrap_or_else(|| Path::new("."));
    let prints: Vec<_> = xml
        .descendants()
        .filter(|node| node.is_element() && node.tag_name().name() == "Print")
        .collect();
    if prints.is_empty() {
        return Err("BTXML contains no <Print> command".into());
    }
    if dry_run {
        std::fs::create_dir_all(out_dir)?;
    }
    let mut job_index = 0usize;
    for print in prints {
        let format = print
            .children()
            .find(|node| node.is_element() && node.tag_name().name() == "Format")
            .and_then(|node| node.text())
            .ok_or("BTXML <Print> is missing <Format>")?;
        let format_path = {
            let path = Path::new(format.trim());
            if path.is_absolute() {
                path.to_path_buf()
            } else {
                base.join(path)
            }
        };
        let doc = load_any_document(&format_path, dpi)?;
        let mut values: HashMap<String, String> = doc
            .variables
            .iter()
            .map(|variable| (variable.name.clone(), variable.value.clone()))
            .collect();
        for substring in print
            .children()
            .filter(|node| node.is_element() && node.tag_name().name() == "NamedSubString")
        {
            let Some(name) = substring.attribute("Name") else {
                continue;
            };
            let value = substring
                .children()
                .find(|node| node.is_element() && node.tag_name().name() == "Value")
                .and_then(|node| node.text())
                .unwrap_or_default();
            values.insert(name.to_string(), value.to_string());
        }
        let setup = print
            .children()
            .find(|node| node.is_element() && node.tag_name().name() == "PrintSetup");
        let copies = copies_override
            .or_else(|| {
                setup
                    .and_then(|node| child_text(node, "IdenticalCopiesOfLabel"))
                    .and_then(|text| text.trim().parse().ok())
            })
            .unwrap_or(1)
            .max(1);
        let printer_name = setup
            .and_then(|node| child_text(node, "Printer"))
            .map(str::to_string)
            .or_else(|| printer_override.map(str::to_string));
        let serial_count = setup
            .and_then(|node| child_text(node, "NumberSerializedLabels"))
            .and_then(|text| text.trim().parse::<usize>().ok())
            .unwrap_or(0)
            .max(1);
        let protocol = match protocol_override {
            Some(value) => protocol_from_name(value)?,
            None => detect_protocol(printer_name.as_deref()),
        };
        for row in 0..serial_count {
            let ctx = ResolveContext::at(&values, row, local_now());
            let bytes = render_job_context(&doc, dpi, 2.0, 4.0, 8, copies, &ctx, protocol)?;
            job_index += 1;
            if dry_run {
                let path = out_dir.join(format!("{job_index:04}.{}", protocol.extension()));
                std::fs::write(&path, &bytes)?;
                println!(
                    "btxml job {job_index}: {} ({} bytes)",
                    path.display(),
                    bytes.len()
                );
            } else {
                let name = printer_name
                    .clone()
                    .or_else(default_printer)
                    .ok_or("no printer given and no Windows default printer")?;
                let sent = send_raw(&name, &bytes, &doc.name)?;
                println!("btxml job {job_index}: sent {sent} bytes to {name}");
            }
        }
    }
    Ok(())
}

fn child_text<'a>(node: roxmltree::Node<'a, 'a>, name: &str) -> Option<&'a str> {
    node.children()
        .find(|child| child.is_element() && child.tag_name().name() == name)
        .and_then(|child| child.text())
}

fn load_any_document(path: &Path, dpi: f64) -> Result<Document, Box<dyn std::error::Error>> {
    if path
        .extension()
        .is_some_and(|extension| extension.eq_ignore_ascii_case("btw"))
    {
        let btw = BtwFile::open(path)?;
        let name = path
            .file_stem()
            .and_then(|value| value.to_str())
            .unwrap_or("Imported BTW");
        Ok(btw.to_document(name, None, dpi)?)
    } else {
        Ok(Document::load(path)?)
    }
}

fn render_job(
    doc: &Document,
    dpi: f64,
    gap: f64,
    speed: f64,
    density: i32,
    copies: u32,
    protocol: Protocol,
) -> Result<Vec<u8>, Box<dyn std::error::Error>> {
    let bytes = match protocol {
        Protocol::Tspl => render_tspl_copies(doc, dpi, gap, speed, density, copies)?,
        Protocol::Zpl => render_zpl(doc, dpi, copies)?,
        Protocol::Epl => render_epl(doc, dpi, gap, speed, density, copies)?,
        Protocol::Cpcl => render_cpcl(doc, dpi, copies)?,
        Protocol::Ipl => render_ipl(doc, dpi, copies)?,
        Protocol::Dpl => render_dpl(doc, dpi, speed, density, copies)?,
    };
    Ok(bytes)
}

#[allow(clippy::too_many_arguments)]
fn render_job_context(
    doc: &Document,
    dpi: f64,
    gap: f64,
    speed: f64,
    density: i32,
    copies: u32,
    ctx: &ResolveContext<'_>,
    protocol: Protocol,
) -> Result<Vec<u8>, Box<dyn std::error::Error>> {
    let bytes = match protocol {
        Protocol::Tspl => render_tspl_context(doc, dpi, gap, speed, density, copies, ctx)?,
        Protocol::Zpl => render_zpl_context(doc, dpi, copies, ctx)?,
        Protocol::Epl => render_epl_context(doc, dpi, gap, speed, density, copies, ctx)?,
        Protocol::Cpcl => render_cpcl_context(doc, dpi, copies, ctx)?,
        Protocol::Ipl => render_ipl_context(doc, dpi, copies, ctx)?,
        Protocol::Dpl => render_dpl_context(doc, dpi, speed, density, copies, ctx)?,
    };
    Ok(bytes)
}

fn element_kind(e: &label_core::Element) -> &'static str {
    match e {
        label_core::Element::Text(_) => "text",
        label_core::Element::Shape(_) => "shape",
        label_core::Element::Line(_) => "line",
        label_core::Element::Barcode(_) => "barcode",
        label_core::Element::Qr(_) => "qr",
        label_core::Element::Image(_) => "image",
        label_core::Element::Path(_) => "path",
        label_core::Element::Table(_) => "table",
    }
}

fn read_csv_rows(path: &Path) -> Result<Vec<HashMap<String, String>>, Box<dyn std::error::Error>> {
    let mut reader = csv::Reader::from_path(path)?;
    let headers = reader.headers()?.clone();
    let mut rows = Vec::new();
    for record in reader.records() {
        let record = record?;
        let mut values = HashMap::new();
        for (header, value) in headers.iter().zip(record.iter()) {
            values.insert(header.to_string(), value.to_string());
        }
        rows.push(values);
    }
    Ok(rows)
}

fn read_xlsx_rows(
    path: &Path,
    sheet: Option<&str>,
) -> Result<Vec<HashMap<String, String>>, Box<dyn std::error::Error>> {
    let mut workbook = calamine::open_workbook_auto(path)?;
    let range = match sheet {
        Some(selector) => {
            let names = workbook.sheet_names();
            let index = match selector.parse::<usize>() {
                Ok(index) => index,
                Err(_) => names
                    .iter()
                    .position(|name| name.eq_ignore_ascii_case(selector))
                    .ok_or_else(|| {
                        format!("worksheet {selector:?} not found; available: {names:?}")
                    })?,
            };
            workbook
                .worksheet_range_at(index)
                .ok_or_else(|| format!("worksheet index {index} not found"))??
        }
        None => workbook
            .worksheet_range_at(0)
            .ok_or("the workbook has no worksheet")??,
    };
    let mut rows = range.rows();
    let headers: Vec<String> = rows
        .next()
        .ok_or("the worksheet is empty")?
        .iter()
        .map(|cell| cell.to_string())
        .collect();
    let mut out = Vec::new();
    for row in rows {
        let mut values = HashMap::new();
        for (header, cell) in headers.iter().zip(row.iter()) {
            values.insert(header.clone(), cell.to_string());
        }
        out.push(values);
    }
    Ok(out)
}

fn read_sqlite_rows(
    path: &Path,
    table: &str,
    query: Option<&str>,
) -> Result<Vec<HashMap<String, String>>, Box<dyn std::error::Error>> {
    let conn = rusqlite::Connection::open(path)?;
    let sql = match query {
        Some(query) => query.to_string(),
        None => {
            let table = table.replace('"', "\"\"");
            format!("SELECT * FROM \"{table}\"")
        }
    };
    let mut statement = conn.prepare(&sql)?;
    let headers: Vec<String> = statement
        .column_names()
        .map(|name| name.to_string())
        .collect();
    let mut rows = statement.query([])?;
    let mut out = Vec::new();
    while let Some(row) = rows.next()? {
        let mut values = HashMap::new();
        for (index, header) in headers.iter().enumerate() {
            let value = row.get_ref(index)?;
            values.insert(header.clone(), sqlite_value_to_string(value));
        }
        out.push(values);
    }
    Ok(out)
}

fn read_odbc_rows(
    connection_string: &str,
    query: &str,
) -> Result<Vec<HashMap<String, String>>, Box<dyn std::error::Error>> {
    let environment = Environment::new()?;
    let connection = environment
        .connect_with_connection_string(connection_string, ConnectionOptions::default())?;
    let mut cursor = connection
        .execute(query, (), None)?
        .ok_or("ODBC query returned no result set")?;
    let headers: Vec<String> = cursor.column_names()?.collect::<Result<Vec<_>, _>>()?;
    let mut buffers = TextRowSet::for_cursor(500, &mut cursor, Some(8192))?;
    let mut row_set_cursor = cursor.bind_buffer(&mut buffers)?;
    let mut out = Vec::new();
    while let Some(batch) = row_set_cursor.fetch()? {
        for row in 0..batch.num_rows() {
            let mut values = HashMap::new();
            for (column, name) in headers.iter().enumerate() {
                let text = batch
                    .at(column, row)
                    .map(|bytes| String::from_utf8_lossy(bytes).into_owned())
                    .unwrap_or_default();
                values.insert(name.clone(), text);
            }
            out.push(values);
        }
    }
    Ok(out)
}

fn read_xml_rows(
    path: &Path,
    record_tag: Option<&str>,
) -> Result<Vec<HashMap<String, String>>, Box<dyn std::error::Error>> {
    let text = std::fs::read_to_string(path)?;
    let document = roxmltree::Document::parse(&text)?;
    let records: Vec<roxmltree::Node<'_, '_>> = if let Some(tag) = record_tag {
        let nodes: Vec<_> = document
            .descendants()
            .filter(|node| node.is_element() && node.tag_name().name() == tag)
            .collect();
        if nodes.is_empty() {
            return Err(
                format!("XML record element {tag:?} not found in {}", path.display()).into(),
            );
        }
        nodes
    } else {
        // Prefer repeated container elements (records with child fields); fall
        // back to repeated leaf elements (records expressed as attributes).
        let repeated = |containers_only: bool| {
            let mut counts: HashMap<&str, usize> = HashMap::new();
            for node in document.descendants().filter(|node| {
                node.is_element()
                    && (!containers_only || node.children().any(|child| child.is_element()))
            }) {
                *counts.entry(node.tag_name().name()).or_insert(0) += 1;
            }
            counts
                .into_iter()
                .filter(|(_, count)| *count > 1)
                .max_by_key(|(_, count)| *count)
                .map(|(tag, _)| tag.to_string())
        };
        match repeated(true).or_else(|| repeated(false)) {
            Some(tag) => document
                .descendants()
                .filter(|node| node.is_element() && node.tag_name().name() == tag.as_str())
                .collect(),
            None => vec![document.root_element()],
        }
    };
    let mut rows = Vec::with_capacity(records.len());
    for record in records {
        let mut values = HashMap::new();
        for attribute in record.attributes() {
            values.insert(attribute.name().to_string(), attribute.value().to_string());
        }
        for child in record.children().filter(|node| node.is_element()) {
            let key = child
                .attribute("name")
                .or_else(|| child.attribute("id"))
                .unwrap_or_else(|| child.tag_name().name());
            let value = child.text().unwrap_or("").trim();
            values.insert(key.to_string(), value.to_string());
        }
        if values.is_empty()
            && let Some(text) = record.text().map(str::trim).filter(|text| !text.is_empty())
        {
            values.insert("value".to_string(), text.to_string());
        }
        rows.push(values);
    }
    Ok(rows)
}

#[allow(clippy::too_many_arguments)]
fn watch(
    dir: &Path,
    template: &Path,
    out_dir: &Path,
    dpi: f64,
    once: bool,
    interval: u64,
    printer: Option<&str>,
    protocol: Option<&str>,
    copies: u32,
    dry_run: bool,
) -> Result<(), Box<dyn std::error::Error>> {
    let raw_protocol = match protocol {
        Some(value) => protocol_from_name(value)?,
        None => detect_protocol(printer),
    };
    if protocol.is_some() && printer.is_none() && !dry_run {
        return Err("--protocol requires --printer or --dry-run".into());
    }
    let doc = Document::load(template)?;
    std::fs::create_dir_all(dir)?;
    std::fs::create_dir_all(out_dir)?;
    let mut processed = HashSet::new();
    let mut pending: HashMap<String, (u64, u64)> = HashMap::new();
    let mut failures: HashMap<String, u32> = HashMap::new();
    let mut renderer = Renderer::new();
    loop {
        let mut paths: Vec<PathBuf> = std::fs::read_dir(dir)?
            .filter_map(|entry| entry.ok())
            .map(|entry| entry.path())
            .collect();
        paths.sort();
        for path in paths {
            let extension = path
                .extension()
                .and_then(|extension| extension.to_str())
                .unwrap_or("")
                .to_ascii_lowercase();
            if extension != "csv" && extension != "xlsx" && extension != "xml" {
                continue;
            }
            let key = path.to_string_lossy().to_string();
            if processed.contains(&key) {
                continue;
            }
            if !once {
                // Wait until size and mtime are unchanged for one poll before
                // parsing, so files still being copied are not half-read.
                let signature = std::fs::metadata(&path)
                    .ok()
                    .map(|metadata| {
                        let modified = metadata
                            .modified()
                            .ok()
                            .and_then(|time| time.duration_since(UNIX_EPOCH).ok())
                            .map(|duration| duration.as_secs())
                            .unwrap_or(0);
                        (metadata.len(), modified)
                    })
                    .unwrap_or((0, 0));
                if pending.get(&key) != Some(&signature) {
                    pending.insert(key.clone(), signature);
                    continue;
                }
                pending.remove(&key);
            }
            let result = (|| -> Result<usize, Box<dyn std::error::Error>> {
                let rows = match extension.as_str() {
                    "csv" => read_csv_rows(&path)?,
                    "xlsx" => read_xlsx_rows(&path, None)?,
                    "xml" => read_xml_rows(&path, None)?,
                    _ => unreachable!(),
                };
                let count = rows.len();
                let stem = path
                    .file_stem()
                    .and_then(|stem| stem.to_str())
                    .unwrap_or("batch");
                let sub_dir = out_dir.join(stem);
                std::fs::create_dir_all(&sub_dir)?;
                let now = local_now();
                for (index, values) in rows.into_iter().enumerate() {
                    let ctx = ResolveContext::at(&values, index, now);
                    if printer.is_some() || dry_run {
                        let bytes =
                            render_job_context(&doc, dpi, 2.0, 4.0, 8, copies, &ctx, raw_protocol)?;
                        if dry_run {
                            let path = sub_dir.join(format!(
                                "{:04}.{}",
                                index + 1,
                                raw_protocol.extension()
                            ));
                            std::fs::write(&path, bytes)?;
                        } else if let Some(name) = printer {
                            send_raw(name, &bytes, &doc.name)?;
                        }
                    } else {
                        let rgba = renderer.render_context(&doc, dpi, &ctx)?;
                        rgba.save(sub_dir.join(format!("{:04}.png", index + 1)))?;
                    }
                }
                Ok(count)
            })();
            match result {
                Ok(count) => println!(
                    "watch: {} -> {count} page(s) in {}",
                    path.display(),
                    out_dir
                        .join(
                            path.file_stem()
                                .and_then(|stem| stem.to_str())
                                .unwrap_or("batch")
                        )
                        .display()
                ),
                Err(err) => {
                    let attempts = failures.entry(key.clone()).or_insert(0);
                    *attempts += 1;
                    eprintln!(
                        "watch: {} failed (attempt {attempts}/3): {err}",
                        path.display()
                    );
                    if *attempts >= 3 {
                        processed.insert(key.clone());
                    }
                    continue;
                }
            }
            processed.insert(key);
        }
        if once {
            break;
        }
        std::thread::sleep(Duration::from_secs(interval.max(1)));
    }
    Ok(())
}

fn serve(
    host: &str,
    port: u16,
    template: Option<&Path>,
    tokens: &[TokenRule],
    tls: Option<&(PathBuf, PathBuf)>,
    root: &Path,
) -> Result<(), Box<dyn std::error::Error>> {
    let listener = TcpListener::bind((host, port))?;
    let fallback = Arc::new(template.map(|path| path.to_path_buf()));
    let tokens = Arc::new(tokens.to_vec());
    let root = Arc::new(root.to_path_buf());
    let tls_config = tls
        .map(|(cert, key)| load_tls_config(cert, key))
        .transpose()?
        .map(Arc::new);
    let scheme = if tls_config.is_some() {
        "https"
    } else {
        "http"
    };
    println!(
        "serving on {scheme}://{host}:{port} (library: {})",
        root.display()
    );
    let _ = std::io::stdout().flush();
    for incoming in listener.incoming() {
        match incoming {
            Ok(stream) => {
                let remote = stream
                    .peer_addr()
                    .map(|address| address.ip().to_string())
                    .unwrap_or_default();
                stream.set_read_timeout(Some(Duration::from_secs(10)))?;
                let fallback = Arc::clone(&fallback);
                let tokens = Arc::clone(&tokens);
                let root = Arc::clone(&root);
                let tls_config = tls_config.clone();
                std::thread::spawn(move || {
                    if let Some(config) = tls_config {
                        let connection = match rustls::ServerConnection::new(config) {
                            Ok(connection) => connection,
                            Err(err) => {
                                eprintln!("tls handshake error: {err}");
                                return;
                            }
                        };
                        let mut stream = rustls::StreamOwned::new(connection, stream);
                        if let Err(err) = handle_http(
                            &mut stream,
                            fallback.as_deref(),
                            tokens.as_slice(),
                            root.as_path(),
                            &remote,
                        ) {
                            eprintln!("request error: {err}");
                        }
                    } else if let Err(err) = handle_http(
                        stream,
                        fallback.as_deref(),
                        tokens.as_slice(),
                        root.as_path(),
                        &remote,
                    ) {
                        eprintln!("request error: {err}");
                    }
                });
            }
            Err(err) => eprintln!("accept error: {err}"),
        }
    }
    Ok(())
}

#[allow(deprecated)]
fn load_tls_config(
    cert_path: &Path,
    key_path: &Path,
) -> Result<rustls::ServerConfig, Box<dyn std::error::Error>> {
    let certs = rustls_pemfile::certs(&mut BufReader::new(std::fs::File::open(cert_path)?))
        .collect::<Result<Vec<_>, _>>()?;
    let key = rustls_pemfile::private_key(&mut BufReader::new(std::fs::File::open(key_path)?))?
        .ok_or("no private key in TLS key file")?;
    Ok(rustls::ServerConfig::builder_with_provider(Arc::new(
        rustls::crypto::ring::default_provider(),
    ))
    .with_safe_default_protocol_versions()?
    .with_no_client_auth()
    .with_single_cert(certs, key)?)
}

fn handle_http<S: Read + Write>(
    mut stream: S,
    fallback: Option<&Path>,
    tokens: &[TokenRule],
    root: &Path,
    remote: &str,
) -> Result<(), Box<dyn std::error::Error>> {
    let mut reader = BufReader::new(&mut stream);
    let mut request_line = String::new();
    if reader.read_line(&mut request_line)? == 0 {
        return Ok(());
    }
    let mut parts = request_line.split_whitespace();
    let method = parts.next().unwrap_or("").to_ascii_uppercase();
    let path = parts.next().unwrap_or("/");
    let mut content_length = 0usize;
    let mut authorization = None;
    loop {
        let mut line = String::new();
        if reader.read_line(&mut line)? == 0 || line == "\r\n" || line == "\n" {
            break;
        }
        if let Some((name, value)) = line.split_once(':') {
            if name.eq_ignore_ascii_case("content-length") {
                content_length = value.trim().parse().unwrap_or(0);
            } else if name.eq_ignore_ascii_case("authorization") {
                authorization = Some(value.trim().to_string());
            }
        }
    }
    if content_length > 4 * 1024 * 1024 {
        return respond_error(&mut stream, 413, "body too large");
    }
    let mut body = vec![0u8; content_length];
    if content_length > 0 {
        reader.read_exact(&mut body)?;
    }
    drop(reader);
    let mut request_tokens = tokens.to_vec();
    let system_path = root.join("system.db");
    let system_auth = system_path.exists();
    if system_auth {
        let system = SystemStore::open(&system_path)?;
        for (role, hash) in system.active_tokens()? {
            let role = role_from_name(&role)
                .ok_or_else(|| format!("invalid role {role:?} in system database"))?;
            request_tokens.push(TokenRule {
                secret: hash,
                role,
                hashed: true,
            });
        }
    }
    if system_auth && request_tokens.is_empty() {
        // The system database is enabled but has no active users: do not
        // silently fall back to open access.
        request_tokens.push(TokenRule {
            secret: "__system_db_no_active_users__".to_string(),
            role: Role::Viewer,
            hashed: false,
        });
    }
    let tokens = request_tokens.as_slice();
    match (method.as_str(), path) {
        ("GET", "/") => {
            let templates = Store::new(root)
                .and_then(|store| store.list_labels())
                .unwrap_or_default();
            let page = portal_html(fallback, &templates);
            respond(
                &mut stream,
                200,
                "text/html; charset=utf-8",
                page.as_bytes(),
            )
        }
        ("GET", "/templates") => {
            let templates = match Store::new(root).and_then(|store| store.list_labels()) {
                Ok(labels) => labels,
                Err(err) => return respond_error(&mut stream, 500, &err.to_string()),
            };
            let payload = serde_json::to_string(
                &templates
                    .iter()
                    .map(|entry| {
                        serde_json::json!({
                            "name": entry.name,
                            "uid": entry.uid,
                            "path": entry.path,
                            "modified": entry.modified,
                        })
                    })
                    .collect::<Vec<_>>(),
            )?;
            respond(&mut stream, 200, "application/json", payload.as_bytes())
        }
        ("GET", "/health") => {
            let template_count = Store::new(root)
                .and_then(|store| store.list_labels())
                .map(|labels| labels.len())
                .unwrap_or(0);
            let payload = serde_json::json!({
                "status": "ok",
                "version": env!("CARGO_PKG_VERSION"),
                "templates": template_count,
            })
            .to_string();
            respond(&mut stream, 200, "application/json", payload.as_bytes())
        }
        ("GET", "/audit") => {
            if let Err((status, message)) =
                require_role(tokens, Role::Admin, authorization.as_deref(), None)
            {
                return respond_error(&mut stream, status, &message);
            }
            let records = match Store::new(root).and_then(|store| store.audit()) {
                Ok(records) => records,
                Err(err) => return respond_error(&mut stream, 500, &err.to_string()),
            };
            let payload = serde_json::to_string(&records)?;
            respond(&mut stream, 200, "application/json", payload.as_bytes())
        }
        ("POST", "/render") => render_http(
            &mut stream,
            fallback,
            &body,
            root,
            remote,
            tokens,
            authorization.as_deref(),
        ),
        ("POST", "/render-form") => render_form(
            &mut stream,
            fallback,
            &body,
            root,
            remote,
            tokens,
            authorization.as_deref(),
        ),
        _ => respond_error(&mut stream, 404, "not found"),
    }
}

fn resolve_template_spec(
    spec: Option<&str>,
    fallback: Option<&Path>,
    root: &Path,
) -> Result<PathBuf, (u16, String)> {
    if let Some(spec) = spec.filter(|value| !value.trim().is_empty()) {
        let path = PathBuf::from(spec);
        if path.is_file() {
            return Ok(path);
        }
        if let Ok(store) = Store::new(root)
            && let Ok(labels) = store.list_labels()
            && let Some(entry) = labels.into_iter().find(|entry| {
                entry.name.eq_ignore_ascii_case(spec)
                    || entry.uid.eq_ignore_ascii_case(spec)
                    || Path::new(&entry.path)
                        .file_stem()
                        .and_then(|stem| stem.to_str())
                        .is_some_and(|stem| stem.eq_ignore_ascii_case(spec))
            })
        {
            return Ok(PathBuf::from(entry.path));
        }
        return Err((400, format!("template {spec:?} not found")));
    }
    fallback
        .map(Path::to_path_buf)
        .ok_or_else(|| (400, "template is required".to_string()))
}

#[allow(clippy::too_many_arguments)]
fn audit_render(
    root: &Path,
    remote: &str,
    template: &str,
    format: &str,
    dpi: f64,
    row: usize,
    status: u16,
    bytes: usize,
    error: &str,
) {
    let timestamp = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|duration| duration.as_secs())
        .unwrap_or(0);
    if let Ok(store) = Store::new(root) {
        let record = AuditRecord {
            timestamp,
            remote: remote.to_string(),
            template: template.to_string(),
            format: format.to_string(),
            dpi,
            row,
            status,
            bytes,
            error: error.to_string(),
        };
        let _ = store.record_audit(&record);
    }
}

fn render_http<S: Write>(
    stream: &mut S,
    fallback: Option<&Path>,
    body: &[u8],
    root: &Path,
    remote: &str,
    tokens: &[TokenRule],
    authorization: Option<&str>,
) -> Result<(), Box<dyn std::error::Error>> {
    let value: serde_json::Value = match serde_json::from_slice(body) {
        Ok(value) => value,
        Err(err) => {
            audit_render(
                root,
                remote,
                "",
                "",
                0.0,
                0,
                400,
                0,
                &format!("invalid JSON: {err}"),
            );
            return respond_error(stream, 400, &format!("invalid JSON: {err}"));
        }
    };
    let body_token = value.get("token").and_then(|value| value.as_str());
    if let Err((status, message)) = require_role(tokens, Role::Operator, authorization, body_token)
    {
        return respond_error(stream, status, &message);
    }
    let template = match resolve_template_spec(
        value.get("template").and_then(|value| value.as_str()),
        fallback,
        root,
    ) {
        Ok(template) => template,
        Err((status, message)) => {
            audit_render(root, remote, "", "", 0.0, 0, status, 0, &message);
            return respond_error(stream, status, &message);
        }
    };
    let values = values_from_json(&value);
    let dpi = value
        .get("dpi")
        .and_then(|value| value.as_f64())
        .unwrap_or(203.0);
    if !(72.0..=1200.0).contains(&dpi) {
        return respond_error(stream, 400, "dpi must be between 72 and 1200");
    }
    let row = value
        .get("row")
        .and_then(|value| value.as_u64())
        .unwrap_or(0) as usize;
    let format = value
        .get("format")
        .and_then(|value| value.as_str())
        .unwrap_or("png")
        .to_ascii_lowercase();
    match render_request(&template, &values, row, dpi, &format) {
        Ok((content_type, bytes)) => {
            audit_render(
                root,
                remote,
                &template.display().to_string(),
                &format,
                dpi,
                row,
                200,
                bytes.len(),
                "",
            );
            respond(stream, 200, content_type, &bytes)
        }
        Err((status, message)) => {
            audit_render(
                root,
                remote,
                &template.display().to_string(),
                &format,
                dpi,
                row,
                status,
                0,
                &message,
            );
            respond_error(stream, status, &message)
        }
    }
}

fn render_form<S: Write>(
    stream: &mut S,
    fallback: Option<&Path>,
    body: &[u8],
    root: &Path,
    remote: &str,
    tokens: &[TokenRule],
    authorization: Option<&str>,
) -> Result<(), Box<dyn std::error::Error>> {
    let form = parse_form(body);
    let body_token = form.get("token").map(String::as_str);
    if let Err((status, message)) = require_role(tokens, Role::Operator, authorization, body_token)
    {
        return respond_error(stream, status, &message);
    }
    let template = match resolve_template_spec(
        form.get("template")
            .filter(|value| !value.trim().is_empty())
            .map(String::as_str),
        fallback,
        root,
    ) {
        Ok(template) => template,
        Err((status, message)) => {
            audit_render(root, remote, "", "", 0.0, 0, status, 0, &message);
            return respond_error(stream, status, &message);
        }
    };
    let values = match form.get("values").filter(|value| !value.trim().is_empty()) {
        Some(raw) => match serde_json::from_str::<serde_json::Value>(raw) {
            Ok(value) => values_from_object(&value),
            Err(err) => return respond_error(stream, 400, &format!("invalid values JSON: {err}")),
        },
        None => HashMap::new(),
    };
    let dpi = form
        .get("dpi")
        .and_then(|value| value.parse::<f64>().ok())
        .unwrap_or(203.0);
    if !(72.0..=1200.0).contains(&dpi) {
        return respond_error(stream, 400, "dpi must be between 72 and 1200");
    }
    let row = form
        .get("row")
        .and_then(|value| value.parse::<usize>().ok())
        .unwrap_or(0);
    let format = form
        .get("format")
        .map(|value| value.to_ascii_lowercase())
        .unwrap_or_else(|| "png".to_string());
    match render_request(&template, &values, row, dpi, &format) {
        Ok((content_type, bytes)) => {
            audit_render(
                root,
                remote,
                &template.display().to_string(),
                &format,
                dpi,
                row,
                200,
                bytes.len(),
                "",
            );
            respond(stream, 200, content_type, &bytes)
        }
        Err((status, message)) => {
            audit_render(
                root,
                remote,
                &template.display().to_string(),
                &format,
                dpi,
                row,
                status,
                0,
                &message,
            );
            respond_error(stream, status, &message)
        }
    }
}

fn values_from_json(value: &serde_json::Value) -> HashMap<String, String> {
    value
        .get("values")
        .map(values_from_object)
        .unwrap_or_default()
}

fn values_from_object(value: &serde_json::Value) -> HashMap<String, String> {
    let mut values = HashMap::new();
    if let Some(map) = value.as_object() {
        for (name, value) in map {
            let text = match value {
                serde_json::Value::String(text) => text.clone(),
                serde_json::Value::Number(number) => number.to_string(),
                serde_json::Value::Bool(flag) => flag.to_string(),
                _ => continue,
            };
            values.insert(name.clone(), text);
        }
    }
    values
}

fn render_request(
    template: &Path,
    values: &HashMap<String, String>,
    row: usize,
    dpi: f64,
    format: &str,
) -> Result<(&'static str, Vec<u8>), (u16, String)> {
    let doc =
        Document::load(template).map_err(|err| (400, format!("cannot load template: {err}")))?;
    let ctx = ResolveContext::at(values, row, local_now());
    match format {
        "png" => {
            let mut renderer = Renderer::new();
            let rgba = renderer
                .render_context(&doc, dpi, &ctx)
                .map_err(|err| (500, err.to_string()))?;
            let mut bytes = Vec::new();
            image::DynamicImage::ImageRgba8(rgba)
                .write_to(
                    &mut std::io::Cursor::new(&mut bytes),
                    image::ImageFormat::Png,
                )
                .map_err(|err| (500, err.to_string()))?;
            Ok(("image/png", bytes))
        }
        "zpl" => render_zpl_context(&doc, dpi, 1, &ctx)
            .map(|bytes| ("application/octet-stream", bytes))
            .map_err(|err| (500, err.to_string())),
        "tspl" => render_tspl_context(&doc, dpi, 2.0, 4.0, 8, 1, &ctx)
            .map(|bytes| ("application/octet-stream", bytes))
            .map_err(|err| (500, err.to_string())),
        "epl" => render_epl_context(&doc, dpi, 2.0, 4.0, 8, 1, &ctx)
            .map(|bytes| ("application/octet-stream", bytes))
            .map_err(|err| (500, err.to_string())),
        "cpcl" => render_cpcl_context(&doc, dpi, 1, &ctx)
            .map(|bytes| ("application/octet-stream", bytes))
            .map_err(|err| (500, err.to_string())),
        "ipl" => render_ipl_context(&doc, dpi, 1, &ctx)
            .map(|bytes| ("application/octet-stream", bytes))
            .map_err(|err| (500, err.to_string())),
        "dpl" => render_dpl_context(&doc, dpi, 4.0, 8, 1, &ctx)
            .map(|bytes| ("application/octet-stream", bytes))
            .map_err(|err| (500, err.to_string())),
        other => Err((
            400,
            format!("unsupported format {other:?}; use png, zpl, tspl, epl, cpcl, ipl or dpl"),
        )),
    }
}

fn parse_form(body: &[u8]) -> HashMap<String, String> {
    let text = String::from_utf8_lossy(body);
    let mut fields = HashMap::new();
    for pair in text.split('&') {
        let (name, value) = pair.split_once('=').unwrap_or((pair, ""));
        fields.insert(percent_decode(name), percent_decode(value));
    }
    fields
}

fn percent_decode(value: &str) -> String {
    let bytes = value.as_bytes();
    let mut out = Vec::with_capacity(bytes.len());
    let mut index = 0;
    while index < bytes.len() {
        if bytes[index] == b'%'
            && index + 2 < bytes.len()
            && let (Some(high), Some(low)) =
                (hex_digit(bytes[index + 1]), hex_digit(bytes[index + 2]))
        {
            out.push(high * 16 + low);
            index += 3;
        } else if bytes[index] == b'+' {
            out.push(b' ');
            index += 1;
        } else {
            out.push(bytes[index]);
            index += 1;
        }
    }
    String::from_utf8_lossy(&out).into_owned()
}

fn hex_digit(byte: u8) -> Option<u8> {
    match byte {
        b'0'..=b'9' => Some(byte - b'0'),
        b'a'..=b'f' => Some(byte - b'a' + 10),
        b'A'..=b'F' => Some(byte - b'A' + 10),
        _ => None,
    }
}

fn portal_html(fallback: Option<&Path>, templates: &[label_store::LabelEntry]) -> String {
    let fallback_path = fallback.map(|path| path.display().to_string());
    let mut options = String::new();
    for entry in templates {
        let selected = fallback_path
            .as_deref()
            .is_some_and(|path| path == entry.path);
        options.push_str(&format!(
            "<option value=\"{}\"{}>{}</option>",
            html_escape(&entry.path),
            if selected { " selected" } else { "" },
            html_escape(&entry.name)
        ));
    }
    if let Some(path) = &fallback_path
        && !templates.iter().any(|entry| &entry.path == path)
    {
        options.push_str(&format!(
            "<option value=\"{}\" selected>{}</option>",
            html_escape(path),
            html_escape(path)
        ));
    }
    let template_control = if options.is_empty() {
        format!(
            "<input name=\"template\" value=\"{}\">",
            html_escape(
                fallback_path
                    .as_deref()
                    .unwrap_or("samples/product-label.json")
            )
        )
    } else {
        format!("<select name=\"template\">{options}</select>")
    };
    format!(
        r#"<!doctype html>
<html lang="zh">
<head>
<meta charset="utf-8">
<title>LabelForge Web Print</title>
<style>
body {{ font-family: system-ui, sans-serif; max-width: 860px; margin: 2rem auto; padding: 0 1rem; color: #222; }}
h1 {{ margin-bottom: .25rem; }}
p.lead {{ color: #666; margin-top: 0; }}
form {{ display: grid; gap: .8rem; padding: 1rem; border: 1px solid #ddd; border-radius: 8px; }}
label {{ display: grid; gap: .25rem; font-size: .9rem; }}
input, textarea, select, button {{ font: inherit; padding: .45rem; }}
button {{ width: fit-content; padding: .5rem 1.2rem; cursor: pointer; }}
code {{ background: #f4f4f4; padding: .1rem .3rem; border-radius: 3px; }}
</style>
</head>
<body>
<h1>LabelForge Web Print</h1>
<p class="lead">本地标签渲染门户：从标签库选择模板，提交变量，直接返回 PNG / ZPL / TSPL / EPL / CPCL / IPL / DPL。</p>
<form method="post" action="/render-form">
  <label>Template {template_control}</label>
  <label>API Token <input name="token" type="password" autocomplete="current-password" placeholder="operator:..."></label>
  <label>Values (JSON object) <textarea name="values" rows="5">{{"MODEL":"KCD-102N"}}</textarea></label>
  <label>Row (for {{COUNTER}}) <input name="row" type="number" value="0" min="0"></label>
  <label>DPI <input name="dpi" type="number" value="203" min="72" max="1200"></label>
  <label>Format
    <select name="format">
      <option value="png">PNG</option>
      <option value="zpl">ZPL</option>
      <option value="tspl">TSPL</option>
      <option value="epl">EPL2</option>
      <option value="cpcl">CPCL</option>
      <option value="ipl">IPL</option>
      <option value="dpl">DPL</option>
    </select>
  </label>
  <button type="submit">Render</button>
</form>
<p>API: <code>POST /render</code> with <code>{{template, values, row, dpi, format, token}}</code>; templates: <code>GET /templates</code>; health: <code>GET /health</code>; audit (admin): <code>GET /audit</code>.</p>
</body>
</html>"#
    )
}

fn html_escape(value: &str) -> String {
    value
        .replace('&', "&amp;")
        .replace('<', "&lt;")
        .replace('>', "&gt;")
        .replace('"', "&quot;")
        .replace('\'', "&#39;")
}

fn respond<W: Write>(
    stream: &mut W,
    status: u16,
    content_type: &str,
    body: &[u8],
) -> Result<(), Box<dyn std::error::Error>> {
    let reason = match status {
        200 => "OK",
        400 => "Bad Request",
        401 => "Unauthorized",
        403 => "Forbidden",
        404 => "Not Found",
        413 => "Payload Too Large",
        500 => "Internal Server Error",
        _ => "Error",
    };
    write!(
        stream,
        "HTTP/1.1 {status} {reason}\r\nContent-Type: {content_type}\r\nContent-Length: {}\r\nConnection: close\r\n\r\n",
        body.len()
    )?;
    stream.write_all(body)?;
    stream.flush()?;
    Ok(())
}

fn respond_error<W: Write>(
    stream: &mut W,
    status: u16,
    message: &str,
) -> Result<(), Box<dyn std::error::Error>> {
    let body = serde_json::json!({ "error": message }).to_string();
    respond(stream, status, "application/json", body.as_bytes())
}

fn pick_label_printer() -> Option<String> {
    list_printers().ok().and_then(|printers| {
        printers
            .into_iter()
            .find(|printer| {
                let lower = printer.name.to_ascii_lowercase();
                lower.contains("xprinter")
                    || lower.contains("tsc")
                    || lower.contains("zebra")
                    || lower.contains("label")
            })
            .map(|printer| printer.name)
    })
}

fn record_print(doc: &Document, copies: u32, printer: &str, source: &Path, protocol: &str) {
    record_print_at(
        Path::new("data"),
        doc,
        copies,
        printer,
        source,
        protocol,
        None,
    );
}

#[allow(clippy::too_many_arguments)]
fn record_print_at(
    root: &Path,
    doc: &Document,
    copies: u32,
    printer: &str,
    source: &Path,
    protocol: &str,
    values: Option<&HashMap<String, String>>,
) {
    let timestamp = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_secs())
        .unwrap_or(0);
    if let Ok(store) = Store::new(root) {
        let record = PrintRecord {
            label: doc.name.clone(),
            uid: doc.uid.clone(),
            copies,
            printer: printer.to_string(),
            status: "sent".to_string(),
            timestamp,
            source: source
                .canonicalize()
                .map(|path| path.to_string_lossy().into_owned())
                .unwrap_or_else(|_| source.to_string_lossy().into_owned()),
            protocol: protocol.to_string(),
            values: values.cloned().unwrap_or_else(|| {
                doc.variables
                    .iter()
                    .map(|variable| (variable.name.clone(), variable.value.clone()))
                    .collect()
            }),
        };
        let _ = store.record_print(&record);
    }
}

fn inject_serial(
    values: &mut HashMap<String, String>,
    index: usize,
    start: Option<i64>,
    step: i64,
    field: &str,
) {
    if let Some(start) = start {
        values.insert(field.to_string(), (start + index as i64 * step).to_string());
    }
}

fn validate_udi(data: &str) -> Result<(), Box<dyn std::error::Error>> {
    let elements = parse_gs1(data)?;
    let mut gtin = None;
    let mut production = None;
    let mut expiry = None;
    let mut lot = None;
    let mut serial = None;
    for element in &elements {
        match element.ai.as_str() {
            "01" => gtin = Some(element.value.as_str()),
            "11" => production = Some(element.value.as_str()),
            "17" => expiry = Some(element.value.as_str()),
            "10" => lot = Some(element.value.as_str()),
            "21" => serial = Some(element.value.as_str()),
            _ => {}
        }
        println!("AI {} = {}", element.ai, element.value);
    }
    let mut errors = Vec::new();
    match gtin {
        Some(value) if validate_gtin14(value) => {}
        Some(value) => errors.push(format!("AI (01) GTIN-14 check digit is invalid: {value}")),
        None => errors.push("missing AI (01) GTIN-14".to_string()),
    }
    if production.is_none() && expiry.is_none() {
        errors.push("missing production date (11) or expiration date (17)".to_string());
    }
    for (name, value) in [("11", production), ("17", expiry)] {
        if let Some(value) = value
            && !valid_gs1_date(value)
        {
            errors.push(format!("AI ({name}) date is invalid: {value}"));
        }
    }
    if lot.is_none() && serial.is_none() {
        errors.push("missing lot/batch (10) or serial (21)".to_string());
    }
    if errors.is_empty() {
        println!("udi: valid");
        Ok(())
    } else {
        for error in &errors {
            eprintln!("udi: {error}");
        }
        Err("UDI validation failed".into())
    }
}

fn valid_gs1_date(value: &str) -> bool {
    if value.len() != 6 || !value.bytes().all(|byte| byte.is_ascii_digit()) {
        return false;
    }
    let year = 2000 + value[0..2].parse::<i32>().unwrap_or(0);
    let month = value[2..4].parse::<u32>().unwrap_or(0);
    let day = value[4..6].parse::<u32>().unwrap_or(0);
    if !(1..=12).contains(&month) {
        return false;
    }
    if day == 0 {
        return true;
    }
    NaiveDate::from_ymd_opt(year, month, day).is_some()
}

fn validate_epc(epc: &str) -> Result<(), Box<dyn std::error::Error>> {
    if epc.is_empty()
        || !epc.len().is_multiple_of(2)
        || !epc.chars().all(|ch| ch.is_ascii_hexdigit())
    {
        return Err("EPC must be an even-length hex string".into());
    }
    Ok(())
}

fn apply_sets(doc: &mut Document, sets: &[String]) -> Result<(), Box<dyn std::error::Error>> {
    for pair in sets {
        let Some((name, value)) = pair.split_once('=') else {
            return Err(format!("expected --set name=value, got {pair:?}").into());
        };
        match doc
            .variables
            .iter_mut()
            .find(|variable| variable.name == name)
        {
            Some(variable) => variable.value = value.to_string(),
            None => doc.variables.push(Variable {
                name: name.to_string(),
                value: value.to_string(),
            }),
        }
    }
    Ok(())
}

fn parse_now(value: &str) -> Result<DateTime<Local>, Box<dyn std::error::Error>> {
    if let Ok(parsed) = DateTime::parse_from_rfc3339(value) {
        return Ok(parsed.with_timezone(&Local));
    }
    if let Ok(naive) = NaiveDateTime::parse_from_str(value, "%Y-%m-%d %H:%M:%S") {
        return Ok(Local
            .from_local_datetime(&naive)
            .single()
            .ok_or("ambiguous local time")?);
    }
    if let Ok(date) = NaiveDate::parse_from_str(value, "%Y-%m-%d") {
        let naive = date.and_hms_opt(0, 0, 0).ok_or("invalid date")?;
        return Ok(Local
            .from_local_datetime(&naive)
            .single()
            .ok_or("ambiguous local time")?);
    }
    Err(format!("cannot parse time {value:?}; use RFC3339 or yyyy-MM-dd[ HH:mm:ss]").into())
}

fn sqlite_value_to_string(value: rusqlite::types::ValueRef<'_>) -> String {
    use rusqlite::types::ValueRef;
    match value {
        ValueRef::Null => String::new(),
        ValueRef::Integer(value) => value.to_string(),
        ValueRef::Real(value) => value.to_string(),
        ValueRef::Text(value) => String::from_utf8_lossy(value).into_owned(),
        ValueRef::Blob(value) => format!("<{} bytes>", value.len()),
    }
}
