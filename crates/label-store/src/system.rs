//! Local System Database: persisted users, roles and hashed API tokens.

use crate::StoreError;
use rand::Rng;
use rusqlite::{Connection, OptionalExtension, params};
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use std::fs;
use std::path::Path;
use std::time::{SystemTime, UNIX_EPOCH};

const SCHEMA: &str = r#"
CREATE TABLE IF NOT EXISTS users (
    id INTEGER PRIMARY KEY AUTOINCREMENT,
    name TEXT NOT NULL UNIQUE,
    role TEXT NOT NULL CHECK (role IN ('viewer', 'operator', 'admin')),
    token_hash TEXT NOT NULL UNIQUE,
    disabled INTEGER NOT NULL DEFAULT 0,
    created_at INTEGER NOT NULL,
    last_used INTEGER
);
CREATE TABLE IF NOT EXISTS settings (
    key TEXT PRIMARY KEY,
    value TEXT NOT NULL
);
"#;

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct SystemUser {
    pub id: i64,
    pub name: String,
    pub role: String,
    pub disabled: bool,
    pub created_at: u64,
    pub last_used: Option<u64>,
}

pub struct SystemStore {
    conn: Connection,
}

pub fn hash_token(token: &str) -> String {
    let digest = Sha256::digest(token.as_bytes());
    let mut out = String::with_capacity(64);
    for byte in digest {
        out.push_str(&format!("{byte:02x}"));
    }
    out
}

pub fn generate_token() -> String {
    let bytes: [u8; 32] = rand::rng().random();
    let mut out = String::with_capacity(64);
    for byte in bytes {
        out.push_str(&format!("{byte:02x}"));
    }
    out
}

pub fn validate_role(role: &str) -> Result<(), StoreError> {
    match role {
        "viewer" | "operator" | "admin" => Ok(()),
        other => Err(StoreError::System(format!(
            "unknown role {other:?}; use viewer, operator or admin"
        ))),
    }
}

impl SystemStore {
    pub fn open(path: impl AsRef<Path>) -> Result<Self, StoreError> {
        let path = path.as_ref();
        if let Some(parent) = path.parent() {
            fs::create_dir_all(parent)?;
        }
        let conn = Connection::open(path)?;
        conn.execute_batch(SCHEMA)?;
        Ok(Self { conn })
    }

    fn now() -> u64 {
        SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .map(|duration| duration.as_secs())
            .unwrap_or(0)
    }

    pub fn add_user(&self, name: &str, role: &str, token: &str) -> Result<SystemUser, StoreError> {
        validate_role(role)?;
        let name = name.trim();
        if name.is_empty() {
            return Err(StoreError::System(
                "user name must not be empty".to_string(),
            ));
        }
        if token.trim().is_empty() {
            return Err(StoreError::System("token must not be empty".to_string()));
        }
        self.conn.execute(
            "INSERT INTO users (name, role, token_hash, created_at) VALUES (?1, ?2, ?3, ?4)",
            params![name, role, hash_token(token), Self::now() as i64],
        )?;
        self.get_user(name)?
            .ok_or_else(|| StoreError::System("user insert disappeared".to_string()))
    }

    pub fn list_users(&self) -> Result<Vec<SystemUser>, StoreError> {
        let mut statement = self.conn.prepare(
            "SELECT id, name, role, disabled, created_at, last_used FROM users ORDER BY id",
        )?;
        let rows = statement.query_map([], |row| {
            Ok(SystemUser {
                id: row.get(0)?,
                name: row.get(1)?,
                role: row.get(2)?,
                disabled: row.get::<_, i64>(3)? != 0,
                created_at: row.get::<_, i64>(4)? as u64,
                last_used: row.get::<_, Option<i64>>(5)?.map(|value| value as u64),
            })
        })?;
        Ok(rows.collect::<Result<Vec<_>, _>>()?)
    }

    pub fn get_user(&self, name: &str) -> Result<Option<SystemUser>, StoreError> {
        Ok(self
            .conn
            .query_row(
                "SELECT id, name, role, disabled, created_at, last_used FROM users WHERE name = ?1",
                [name],
                |row| {
                    Ok(SystemUser {
                        id: row.get(0)?,
                        name: row.get(1)?,
                        role: row.get(2)?,
                        disabled: row.get::<_, i64>(3)? != 0,
                        created_at: row.get::<_, i64>(4)? as u64,
                        last_used: row.get::<_, Option<i64>>(5)?.map(|value| value as u64),
                    })
                },
            )
            .optional()?)
    }

    pub fn disable_user(&self, name: &str) -> Result<(), StoreError> {
        let changed = self
            .conn
            .execute("UPDATE users SET disabled = 1 WHERE name = ?1", [name])?;
        if changed == 0 {
            return Err(StoreError::NotFound(name.to_string()));
        }
        Ok(())
    }

    /// Active (role, token hash) pairs for `label serve --system-db`.
    pub fn active_tokens(&self) -> Result<Vec<(String, String)>, StoreError> {
        let mut statement = self
            .conn
            .prepare("SELECT role, token_hash FROM users WHERE disabled = 0 ORDER BY id")?;
        let rows = statement.query_map([], |row| Ok((row.get(0)?, row.get(1)?)))?;
        Ok(rows.collect::<Result<Vec<_>, _>>()?)
    }

    /// Authenticate a raw token and refresh its last-used timestamp.
    pub fn authenticate(&self, token: &str) -> Result<Option<String>, StoreError> {
        let hash = hash_token(token);
        let role = self
            .conn
            .query_row(
                "SELECT role FROM users WHERE token_hash = ?1 AND disabled = 0",
                [&hash],
                |row| row.get::<_, String>(0),
            )
            .optional()?;
        if role.is_some() {
            let _ = self.conn.execute(
                "UPDATE users SET last_used = ?1 WHERE token_hash = ?2",
                params![Self::now() as i64, hash],
            );
        }
        Ok(role)
    }
}
