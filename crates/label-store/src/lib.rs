//! File-based label library, version snapshots and print history.
//!
//! The storage layer is deliberately independent of the renderer and UI so
//! the same library can be used by the CLI, the egui app and future HTTP API.

pub mod system;

use label_core::{Document, Element};
use serde::{Deserialize, Serialize};
use std::collections::HashMap;
use std::fs;
use std::io;
use std::path::{Path, PathBuf};
use std::time::{SystemTime, UNIX_EPOCH};
use thiserror::Error;

#[derive(Debug, Error)]
pub enum StoreError {
    #[error("I/O error: {0}")]
    Io(#[from] io::Error),
    #[error("JSON error: {0}")]
    Json(#[from] serde_json::Error),
    #[error("label not found: {0}")]
    NotFound(String),
    #[error("database error: {0}")]
    Database(#[from] rusqlite::Error),
    #[error("system database error: {0}")]
    System(String),
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ComponentEntry {
    pub name: String,
    pub path: String,
    pub uid: String,
    pub modified: u64,
    pub elements: usize,
}

#[derive(Debug, Deserialize)]
struct ComponentFile {
    #[serde(default)]
    elements: Vec<Element>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct LabelEntry {
    pub name: String,
    pub path: String,
    pub uid: String,
    pub modified: u64,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct VersionEntry {
    pub id: String,
    pub path: String,
    pub saved: u64,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct PrintRecord {
    pub label: String,
    pub uid: String,
    pub copies: u32,
    pub printer: String,
    pub status: String,
    pub timestamp: u64,
    /// Source label JSON at print time, when known.
    #[serde(default)]
    pub source: String,
    /// Protocol used for the job (`tspl`, `zpl`, `epl`, `cpcl`, `gdi`).
    #[serde(default)]
    pub protocol: String,
    /// Variable values used for this job, so reprints reproduce the same data.
    #[serde(default)]
    pub values: HashMap<String, String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct AuditRecord {
    pub timestamp: u64,
    pub remote: String,
    pub template: String,
    pub format: String,
    pub dpi: f64,
    pub row: usize,
    pub status: u16,
    pub bytes: usize,
    #[serde(default)]
    pub error: String,
}

pub struct Store {
    root: PathBuf,
}

impl Store {
    pub fn new(root: impl Into<PathBuf>) -> Result<Self, StoreError> {
        let root = root.into();
        fs::create_dir_all(root.join("library"))?;
        fs::create_dir_all(root.join("versions"))?;
        Ok(Self { root })
    }

    pub fn root(&self) -> &Path {
        &self.root
    }

    fn now_secs() -> u64 {
        SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .map(|d| d.as_secs())
            .unwrap_or(0)
    }

    fn safe_name(name: &str) -> String {
        let cleaned: String = name
            .chars()
            .map(|c| {
                if matches!(c, '/' | '\\' | ':' | '*' | '?' | '"' | '<' | '>' | '|') {
                    '_'
                } else {
                    c
                }
            })
            .collect();
        let trimmed = cleaned.trim().trim_end_matches('.').to_string();
        if trimmed.is_empty() {
            "label".to_string()
        } else {
            trimmed
        }
    }

    fn save_version(&self, doc: &Document) -> Result<VersionEntry, StoreError> {
        let uid = if doc.uid.is_empty() {
            Self::safe_name(&doc.name)
        } else {
            doc.uid.clone()
        };
        let dir = self.root.join("versions").join(Self::safe_name(&uid));
        fs::create_dir_all(&dir)?;
        let mut stamp = Self::now_secs();
        let mut path = dir.join(format!("{stamp}.json"));
        while path.exists() {
            stamp += 1;
            path = dir.join(format!("{stamp}.json"));
        }
        let json = doc.to_json_string()?;
        fs::write(&path, json)?;
        Ok(VersionEntry {
            id: stamp.to_string(),
            path: path.to_string_lossy().into_owned(),
            saved: stamp,
        })
    }

    /// Save a label into `library/`, keeping a version of the previous file.
    pub fn save_label(&self, doc: &Document, name: Option<&str>) -> Result<LabelEntry, StoreError> {
        let name = name.unwrap_or(&doc.name);
        let safe = Self::safe_name(name);
        let path = self.root.join("library").join(format!("{safe}.lbl"));
        if path.exists()
            && let Ok(text) = fs::read_to_string(&path)
            && let Ok(old) = Document::from_json_str(&text)
        {
            self.save_version(&old)?;
        }
        fs::write(&path, doc.to_json_string()?)?;
        self.save_version(doc)?;
        Ok(LabelEntry {
            name: safe,
            path: path.to_string_lossy().into_owned(),
            uid: doc.uid.clone(),
            modified: Self::now_secs(),
        })
    }

    pub fn list_labels(&self) -> Result<Vec<LabelEntry>, StoreError> {
        let dir = self.root.join("library");
        let mut out = Vec::new();
        for entry in fs::read_dir(dir)? {
            let entry = entry?;
            let path = entry.path();
            if path.extension().and_then(|e| e.to_str()) != Some("lbl") {
                continue;
            }
            let Ok(text) = fs::read_to_string(&path) else {
                continue;
            };
            let Ok(doc) = Document::from_json_str(&text) else {
                continue;
            };
            let modified = entry
                .metadata()
                .ok()
                .and_then(|m| m.modified().ok())
                .and_then(|t| t.duration_since(UNIX_EPOCH).ok())
                .map(|d| d.as_secs())
                .unwrap_or(0);
            out.push(LabelEntry {
                name: doc.name,
                path: path.to_string_lossy().into_owned(),
                uid: doc.uid,
                modified,
            });
        }
        out.sort_by_key(|e| std::cmp::Reverse(e.modified));
        Ok(out)
    }

    pub fn save_component(
        &self,
        name: &str,
        elements: &[Element],
    ) -> Result<ComponentEntry, StoreError> {
        let dir = self.root.join("components");
        fs::create_dir_all(&dir)?;
        let safe = Self::safe_name(name);
        let path = dir.join(format!("{safe}.cmp"));
        let payload = serde_json::json!({
            "name": name,
            "uid": format!("component-{}", safe.to_ascii_lowercase()),
            "elements": elements,
        });
        fs::write(&path, serde_json::to_string_pretty(&payload)?)?;
        Ok(ComponentEntry {
            name: name.to_string(),
            path: path.to_string_lossy().into_owned(),
            uid: format!("component-{}", safe.to_ascii_lowercase()),
            modified: Self::now_secs(),
            elements: elements.len(),
        })
    }

    pub fn list_components(&self) -> Result<Vec<ComponentEntry>, StoreError> {
        let dir = self.root.join("components");
        if !dir.exists() {
            return Ok(Vec::new());
        }
        let mut out = Vec::new();
        for entry in fs::read_dir(dir)? {
            let entry = entry?;
            let path = entry.path();
            if path.extension().and_then(|value| value.to_str()) != Some("cmp") {
                continue;
            }
            let Ok(text) = fs::read_to_string(&path) else {
                continue;
            };
            let Ok(value) = serde_json::from_str::<serde_json::Value>(&text) else {
                continue;
            };
            let modified = entry
                .metadata()
                .ok()
                .and_then(|metadata| metadata.modified().ok())
                .and_then(|time| time.duration_since(UNIX_EPOCH).ok())
                .map(|duration| duration.as_secs())
                .unwrap_or(0);
            out.push(ComponentEntry {
                name: value
                    .get("name")
                    .and_then(|value| value.as_str())
                    .unwrap_or("component")
                    .to_string(),
                path: path.to_string_lossy().into_owned(),
                uid: value
                    .get("uid")
                    .and_then(|value| value.as_str())
                    .unwrap_or_default()
                    .to_string(),
                modified,
                elements: value
                    .get("elements")
                    .and_then(|value| value.as_array())
                    .map_or(0, Vec::len),
            });
        }
        out.sort_by_key(|entry| std::cmp::Reverse(entry.modified));
        Ok(out)
    }

    pub fn load_component(&self, name_or_uid: &str) -> Result<Vec<Element>, StoreError> {
        let entry = self
            .list_components()?
            .into_iter()
            .find(|entry| {
                entry.name.eq_ignore_ascii_case(name_or_uid)
                    || entry.uid.eq_ignore_ascii_case(name_or_uid)
                    || Path::new(&entry.path)
                        .file_stem()
                        .and_then(|stem| stem.to_str())
                        .is_some_and(|stem| stem.eq_ignore_ascii_case(name_or_uid))
            })
            .ok_or_else(|| StoreError::NotFound(name_or_uid.to_string()))?;
        let text = fs::read_to_string(&entry.path)?;
        let file: ComponentFile = serde_json::from_str(&text)?;
        Ok(file.elements)
    }

    pub fn versions(&self, uid: &str) -> Result<Vec<VersionEntry>, StoreError> {
        let dir = self.root.join("versions").join(Self::safe_name(uid));
        let mut out = Vec::new();
        if !dir.exists() {
            return Ok(out);
        }
        for entry in fs::read_dir(dir)? {
            let entry = entry?;
            let path = entry.path();
            if path.extension().and_then(|e| e.to_str()) != Some("json") {
                continue;
            }
            let id = path
                .file_stem()
                .and_then(|s| s.to_str())
                .unwrap_or_default()
                .to_string();
            let saved = id.parse::<u64>().unwrap_or(0);
            out.push(VersionEntry {
                id,
                path: path.to_string_lossy().into_owned(),
                saved,
            });
        }
        out.sort_by_key(|v| std::cmp::Reverse(v.saved));
        Ok(out)
    }

    pub fn record_print(&self, record: &PrintRecord) -> Result<(), StoreError> {
        Self::append_json_line(&self.root.join("history.jsonl"), record)
    }

    pub fn record_audit(&self, record: &AuditRecord) -> Result<(), StoreError> {
        Self::append_json_line(&self.root.join("audit.jsonl"), record)
    }

    fn append_json_line<T: Serialize>(path: &Path, value: &T) -> Result<(), StoreError> {
        use std::io::Write;
        let line = serde_json::to_string(value)?;
        let mut file = fs::OpenOptions::new()
            .create(true)
            .append(true)
            .open(path)?;
        writeln!(file, "{line}")?;
        Ok(())
    }

    pub fn history(&self) -> Result<Vec<PrintRecord>, StoreError> {
        Self::read_json_lines(&self.root.join("history.jsonl"))
    }

    pub fn audit(&self) -> Result<Vec<AuditRecord>, StoreError> {
        Self::read_json_lines(&self.root.join("audit.jsonl"))
    }

    fn read_json_lines<T: for<'de> Deserialize<'de>>(path: &Path) -> Result<Vec<T>, StoreError> {
        let text = fs::read_to_string(path).unwrap_or_default();
        let mut out = Vec::new();
        for line in text.lines() {
            if line.trim().is_empty() {
                continue;
            }
            if let Ok(record) = serde_json::from_str(line) {
                out.push(record);
            }
        }
        Ok(out)
    }

    /// Find the freshest saved document for a print-history record.
    ///
    /// Lookup order: latest version snapshot for the uid, the original source
    /// path, then a library scan by uid or label name. This makes reprint work
    /// even when the source file has moved, as long as the label was saved.
    pub fn find_document(&self, record: &PrintRecord) -> Result<Document, StoreError> {
        if !record.uid.is_empty() {
            let dir = self
                .root
                .join("versions")
                .join(Self::safe_name(&record.uid));
            if dir.is_dir() {
                let mut snapshots: Vec<PathBuf> = fs::read_dir(&dir)?
                    .filter_map(|entry| entry.ok())
                    .map(|entry| entry.path())
                    .filter(|path| path.extension().and_then(|e| e.to_str()) == Some("json"))
                    .collect();
                snapshots.sort_by_key(|path| {
                    path.file_stem()
                        .and_then(|stem| stem.to_str())
                        .and_then(|stem| stem.parse::<u64>().ok())
                        .unwrap_or(0)
                });
                if let Some(path) = snapshots.pop()
                    && let Ok(text) = fs::read_to_string(path)
                    && let Ok(doc) = Document::from_json_str(&text)
                {
                    return Ok(doc);
                }
            }
        }
        if !record.source.is_empty() && Path::new(&record.source).exists() {
            return Document::load(&record.source).map_err(|err| {
                StoreError::NotFound(format!("cannot load {}: {err}", record.source))
            });
        }
        for path in fs::read_dir(self.root.join("library"))? {
            let path = path?.path();
            if path.extension().and_then(|e| e.to_str()) != Some("lbl") {
                continue;
            }
            let Ok(text) = fs::read_to_string(&path) else {
                continue;
            };
            let Ok(doc) = Document::from_json_str(&text) else {
                continue;
            };
            if (!record.uid.is_empty() && doc.uid == record.uid) || doc.name == record.label {
                return Ok(doc);
            }
        }
        Err(StoreError::NotFound(format!(
            "{} ({})",
            record.label, record.uid
        )))
    }
}
