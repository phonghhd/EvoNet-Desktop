//! Dual-Profile SQLite Storage & Local Hybrid RAG Engine (FTS5 Vietnamese BM25 + Dense Vector RRF).
//!
//! Enforces strict physical isolation between:
//! - Personal Profile:   `<data_dir>/profiles/personal/evonet.db`
//! - Enterprise Profile: `<data_dir>/profiles/enterprise/<org_hash>/evonet.db`
//!
//! Includes `remote_wipe_enterprise_profile()` so offboarded/revoked accounts have all local
//! corporate cache wiped cleanly without touching Personal data.

use crate::embeddings::{bytes_to_vec, cosine_similarity, vec_to_bytes};
use crate::pqc::LocalVaultCipher;
use crate::types::{
    AppMode, ChatMessage, ChatSession, Citation, DpoFeedbackPayload, DpoOutboxItemSummary,
    LocalDocument, PromptItem, RagSearchHit,
};
use crate::vn_text::{fold_vietnamese_accents, TextChunk};
use chrono::Utc;
use rusqlite::{params, Connection};
use sha2::{Digest, Sha256};
use std::collections::HashMap;
use std::fs;
use std::path::{Path, PathBuf};
use thiserror::Error;
use uuid::Uuid;

#[derive(Debug, Error)]
pub enum StorageError {
    #[error("SQLite error: {0}")]
    Sqlite(#[from] rusqlite::Error),
    #[error("Filesystem error: {0}")]
    Io(#[from] std::io::Error),
    #[error("Serialization error: {0}")]
    Json(#[from] serde_json::Error),
    #[error("{0}")]
    Custom(String),
}

pub fn org_profile_hash(server_url: &str) -> String {
    let mut hasher = Sha256::new();
    hasher.update(server_url.trim().trim_end_matches('/').to_ascii_lowercase().as_bytes());
    let hex = format!("{:x}", hasher.finalize());
    hex[..16].to_string()
}

pub struct ProfileStorage {
    data_root: PathBuf,
    profile_id: String,
    db_path: PathBuf,
    vault: LocalVaultCipher,
}

impl ProfileStorage {
    pub fn open_personal(data_root: &Path) -> Result<Self, StorageError> {
        let dir = data_root.join("profiles").join("personal");
        fs::create_dir_all(&dir)?;
        let vault = LocalVaultCipher::open_or_create(&dir, "personal")
            .map_err(|e| StorageError::Custom(e.to_string()))?;
        let storage = Self {
            data_root: data_root.to_path_buf(),
            profile_id: "personal".to_string(),
            db_path: dir.join("evonet.db"),
            vault,
        };
        storage.init_schema()?;
        Ok(storage)
    }

    pub fn open_enterprise(data_root: &Path, server_url: &str) -> Result<Self, StorageError> {
        let hash = org_profile_hash(server_url);
        let dir = data_root.join("profiles").join("enterprise").join(&hash);
        fs::create_dir_all(&dir)?;
        let profile_id = format!("enterprise:{}", hash);
        let vault = LocalVaultCipher::open_or_create(&dir, &profile_id)
            .map_err(|e| StorageError::Custom(e.to_string()))?;
        let storage = Self {
            data_root: data_root.to_path_buf(),
            profile_id,
            db_path: dir.join("evonet.db"),
            vault,
        };
        storage.init_schema()?;
        Ok(storage)
    }

    pub fn profile_id(&self) -> &str {
        &self.profile_id
    }

    pub fn db_path(&self) -> &Path {
        &self.db_path
    }

    fn connect(&self) -> Result<Connection, StorageError> {
        let conn = Connection::open(&self.db_path)?;
        conn.pragma_update(None, "journal_mode", "WAL")?;
        conn.pragma_update(None, "foreign_keys", "ON")?;
        Ok(conn)
    }

    fn init_schema(&self) -> Result<(), StorageError> {
        let conn = self.connect()?;
        conn.execute_batch(
            r#"
            CREATE TABLE IF NOT EXISTS sessions (
                id TEXT PRIMARY KEY,
                title TEXT NOT NULL,
                mode TEXT NOT NULL,
                tenant_id TEXT,
                model TEXT NOT NULL,
                created_at TEXT NOT NULL,
                updated_at TEXT NOT NULL
            );

            CREATE TABLE IF NOT EXISTS messages (
                id TEXT PRIMARY KEY,
                session_id TEXT NOT NULL REFERENCES sessions(id) ON DELETE CASCADE,
                role TEXT NOT NULL,
                content TEXT NOT NULL,
                model TEXT,
                citations_json TEXT NOT NULL DEFAULT '[]',
                dlp_action TEXT,
                dlp_masked_count INTEGER NOT NULL DEFAULT 0,
                rating TEXT,
                corrected_answer TEXT,
                created_at TEXT NOT NULL
            );
            CREATE INDEX IF NOT EXISTS idx_messages_session ON messages(session_id, created_at);

            CREATE TABLE IF NOT EXISTS documents (
                id TEXT PRIMARY KEY,
                name TEXT NOT NULL,
                file_type TEXT NOT NULL,
                size_bytes INTEGER NOT NULL,
                chunk_count INTEGER NOT NULL,
                page_or_sheet_count INTEGER NOT NULL,
                needs_ocr INTEGER NOT NULL DEFAULT 0,
                legacy_font_converted INTEGER NOT NULL DEFAULT 0,
                created_at TEXT NOT NULL
            );

            CREATE TABLE IF NOT EXISTS chunks (
                id TEXT PRIMARY KEY,
                doc_id TEXT NOT NULL REFERENCES documents(id) ON DELETE CASCADE,
                chunk_index INTEGER NOT NULL,
                location TEXT NOT NULL,
                content TEXT NOT NULL,
                folded_content TEXT NOT NULL,
                embedding BLOB NOT NULL
            );
            CREATE INDEX IF NOT EXISTS idx_chunks_doc ON chunks(doc_id);

            CREATE VIRTUAL TABLE IF NOT EXISTS chunks_fts USING fts5(
                chunk_id UNINDEXED,
                doc_id UNINDEXED,
                content,
                folded_content,
                tokenize = 'unicode61 remove_diacritics 2'
            );

            CREATE TABLE IF NOT EXISTS personal_prompts (
                id TEXT PRIMARY KEY,
                title TEXT NOT NULL,
                department TEXT NOT NULL DEFAULT 'Cá nhân',
                content TEXT NOT NULL,
                tags_json TEXT NOT NULL DEFAULT '[]',
                updated_at TEXT NOT NULL
            );

            CREATE TABLE IF NOT EXISTS dpo_outbox (
                id TEXT PRIMARY KEY,
                payload_json TEXT NOT NULL,
                created_at TEXT NOT NULL,
                attempts INTEGER NOT NULL DEFAULT 0,
                last_error TEXT
            );

            CREATE TABLE IF NOT EXISTS kv_settings (
                key TEXT PRIMARY KEY,
                value TEXT NOT NULL
            );
            "#,
        )?;
        // Forward-compatible migration for existing databases created prior to `last_error`
        let _ = conn.execute("ALTER TABLE dpo_outbox ADD COLUMN last_error TEXT", []);
        Ok(())
    }

    fn wipe_enterprise_dir(dir: &Path, org_hash: &str) -> Result<bool, StorageError> {
        let profile_id = format!("enterprise:{}", org_hash);
        // Instant cryptographic erasure: destroy AES-256-GCM key in OS Keychain & overwrite keyfile
        LocalVaultCipher::destroy_key(dir, &profile_id);
        if dir.exists() {
            // Overwrite DB file bytes before unlinking for defense-in-depth
            for fname in ["evonet.db", "evonet.db-wal", "evonet.db-shm"] {
                let p = dir.join(fname);
                if p.is_file() {
                    if let Ok(meta) = fs::metadata(&p) {
                        let zeros = vec![0u8; (meta.len() as usize).min(2 * 1024 * 1024)];
                        let _ = fs::write(&p, zeros);
                    }
                    let _ = fs::remove_file(&p);
                }
            }
            fs::remove_dir_all(dir)?;
            return Ok(true);
        }
        Ok(false)
    }

    /// Securely wipe ALL local Enterprise cache/database files AND cryptographically destroy the AES-256-GCM DEK
    /// for an organization without touching Personal profile.
    pub fn remote_wipe_enterprise_profile(data_root: &Path, server_url: &str) -> Result<bool, StorageError> {
        let hash = org_profile_hash(server_url);
        let dir = data_root.join("profiles").join("enterprise").join(&hash);
        Self::wipe_enterprise_dir(&dir, &hash)
    }

    /// Wipe ALL Enterprise profile directories under `<data_root>/profiles/enterprise/` (including DEKs),
    /// returning all wiped org hashes so associated PQC pins can also be purged.
    pub fn remote_wipe_all_enterprise_profiles(data_root: &Path) -> Result<Vec<String>, StorageError> {
        let ent_root = data_root.join("profiles").join("enterprise");
        let mut wiped_hashes = Vec::new();
        if ent_root.is_dir() {
            if let Ok(entries) = fs::read_dir(&ent_root) {
                for entry in entries.flatten() {
                    let p = entry.path();
                    if let Some(hash) = p.file_name().and_then(|s| s.to_str()).map(|s| s.to_string()) {
                        let _ = Self::wipe_enterprise_dir(&p, &hash);
                        wiped_hashes.push(hash);
                    }
                }
            }
            let _ = fs::remove_dir_all(&ent_root);
        }
        Ok(wiped_hashes)
    }

    pub fn data_root(&self) -> &Path {
        &self.data_root
    }

    // ------------------------------------------------------------------
    // Sessions & Messages
    // ------------------------------------------------------------------
    pub fn create_session(
        &self,
        title: &str,
        mode: AppMode,
        tenant_id: Option<&str>,
        model: &str,
    ) -> Result<ChatSession, StorageError> {
        let conn = self.connect()?;
        let now = Utc::now().to_rfc3339();
        let id = Uuid::new_v4().to_string();
        let mode_str = match mode {
            AppMode::Personal => "personal",
            AppMode::Enterprise => "enterprise",
        };
        let enc_title = self
            .vault
            .encrypt_text(title, &format!("sessions:{}:title", id))
            .map_err(|e| StorageError::Custom(e.to_string()))?;
        conn.execute(
            "INSERT INTO sessions (id, title, mode, tenant_id, model, created_at, updated_at) VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7)",
            params![id, enc_title, mode_str, tenant_id, model, now, now],
        )?;
        Ok(ChatSession {
            id,
            title: title.to_string(),
            mode,
            tenant_id: tenant_id.map(|s| s.to_string()),
            model: model.to_string(),
            created_at: now.clone(),
            updated_at: now,
            message_count: 0,
        })
    }

    pub fn list_sessions(&self, limit: usize) -> Result<Vec<ChatSession>, StorageError> {
        let conn = self.connect()?;
        let mut stmt = conn.prepare(
            "SELECT s.id, s.title, s.mode, s.tenant_id, s.model, s.created_at, s.updated_at,
                    (SELECT COUNT(*) FROM messages m WHERE m.session_id = s.id) as cnt
             FROM sessions s ORDER BY s.updated_at DESC LIMIT ?1",
        )?;
        let rows = stmt.query_map(params![limit as i64], |r| {
            let id: String = r.get(0)?;
            let raw_title: String = r.get(1)?;
            let title = self
                .vault
                .decrypt_text(&raw_title, &format!("sessions:{}:title", id));
            let mode_s: String = r.get(2)?;
            let mode = if mode_s == "enterprise" {
                AppMode::Enterprise
            } else {
                AppMode::Personal
            };
            Ok(ChatSession {
                id,
                title,
                mode,
                tenant_id: r.get(3)?,
                model: r.get(4)?,
                created_at: r.get(5)?,
                updated_at: r.get(6)?,
                message_count: r.get::<_, i64>(7)? as usize,
            })
        })?;
        let mut out = Vec::new();
        for item in rows {
            out.push(item?);
        }
        Ok(out)
    }

    pub fn delete_session(&self, session_id: &str) -> Result<bool, StorageError> {
        let conn = self.connect()?;
        let n = conn.execute("DELETE FROM sessions WHERE id = ?1", params![session_id])?;
        Ok(n > 0)
    }

    #[allow(clippy::too_many_arguments)]
    pub fn append_message(
        &self,
        session_id: &str,
        role: &str,
        content: &str,
        model: Option<&str>,
        citations: &[Citation],
        dlp_action: Option<&str>,
        dlp_masked_count: usize,
    ) -> Result<ChatMessage, StorageError> {
        let conn = self.connect()?;
        let now = Utc::now().to_rfc3339();
        let id = Uuid::new_v4().to_string();
        let cit_json = serde_json::to_string(citations)?;
        let enc_cit = self
            .vault
            .encrypt_text(&cit_json, &format!("messages:{}:citations", id))
            .map_err(|e| StorageError::Custom(e.to_string()))?;
        let enc_content = self
            .vault
            .encrypt_text(content, &format!("messages:{}:content", id))
            .map_err(|e| StorageError::Custom(e.to_string()))?;
        conn.execute(
            "INSERT INTO messages (id, session_id, role, content, model, citations_json, dlp_action, dlp_masked_count, created_at)
             VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9)",
            params![
                id,
                session_id,
                role,
                enc_content,
                model,
                enc_cit,
                dlp_action,
                dlp_masked_count as i64,
                now
            ],
        )?;

        // Auto-title session on first user message (encrypted at rest!)
        if role == "user" {
            let cur_title: Option<String> = conn
                .query_row(
                    "SELECT title FROM sessions WHERE id = ?1",
                    params![session_id],
                    |r| r.get(0),
                )
                .ok()
                .map(|raw: String| {
                    self.vault
                        .decrypt_text(&raw, &format!("sessions:{}:title", session_id))
                });
            if matches!(cur_title.as_deref(), Some("Cuộc trò chuyện mới") | Some("")) {
                let snippet: String = content
                    .split_whitespace()
                    .collect::<Vec<_>>()
                    .join(" ")
                    .chars()
                    .take(56)
                    .collect();
                if !snippet.is_empty() {
                    let enc_snip = self
                        .vault
                        .encrypt_text(&snippet, &format!("sessions:{}:title", session_id))
                        .map_err(|e| StorageError::Custom(e.to_string()))?;
                    conn.execute(
                        "UPDATE sessions SET title = ?1, updated_at = ?2 WHERE id = ?3",
                        params![enc_snip, now, session_id],
                    )?;
                }
            } else {
                conn.execute(
                    "UPDATE sessions SET updated_at = ?1 WHERE id = ?2",
                    params![now, session_id],
                )?;
            }
        } else {
            conn.execute(
                "UPDATE sessions SET updated_at = ?1 WHERE id = ?2",
                params![now, session_id],
            )?;
        }

        Ok(ChatMessage {
            id,
            session_id: session_id.to_string(),
            role: role.to_string(),
            content: content.to_string(),
            model: model.map(|s| s.to_string()),
            citations: citations.to_vec(),
            dlp_action: dlp_action.map(|s| s.to_string()),
            dlp_masked_count,
            rating: None,
            corrected_answer: None,
            created_at: now,
        })
    }

    pub fn get_messages(&self, session_id: &str) -> Result<Vec<ChatMessage>, StorageError> {
        let conn = self.connect()?;
        let mut stmt = conn.prepare(
            "SELECT id, session_id, role, content, model, citations_json, dlp_action, dlp_masked_count, rating, corrected_answer, created_at
             FROM messages WHERE session_id = ?1 ORDER BY created_at ASC",
        )?;
        let rows = stmt.query_map(params![session_id], |r| {
            let id: String = r.get(0)?;
            let raw_content: String = r.get(3)?;
            let cit_raw: String = r.get(5)?;
            let raw_corrected: Option<String> = r.get(9)?;
            let cit_dec = self
                .vault
                .decrypt_text(&cit_raw, &format!("messages:{}:citations", id));
            let citations: Vec<Citation> = serde_json::from_str(&cit_dec).unwrap_or_default();
            let content = self
                .vault
                .decrypt_text(&raw_content, &format!("messages:{}:content", id));
            let corrected_answer = raw_corrected
                .map(|c| self.vault.decrypt_text(&c, &format!("messages:{}:corrected", id)));
            Ok(ChatMessage {
                id,
                session_id: r.get(1)?,
                role: r.get(2)?,
                content,
                model: r.get(4)?,
                citations,
                dlp_action: r.get(6)?,
                dlp_masked_count: r.get::<_, i64>(7)? as usize,
                rating: r.get(8)?,
                corrected_answer,
                created_at: r.get(10)?,
            })
        })?;
        let mut out = Vec::new();
        for item in rows {
            out.push(item?);
        }
        Ok(out)
    }

    pub fn update_message_feedback(
        &self,
        message_id: &str,
        rating: &str,
        corrected_answer: Option<&str>,
    ) -> Result<bool, StorageError> {
        let conn = self.connect()?;
        let enc_corrected = match corrected_answer {
            Some(txt) => Some(
                self.vault
                    .encrypt_text(txt, &format!("messages:{}:corrected", message_id))
                    .map_err(|e| StorageError::Custom(e.to_string()))?,
            ),
            None => None,
        };
        let n = conn.execute(
            "UPDATE messages SET rating = ?1, corrected_answer = COALESCE(?2, corrected_answer) WHERE id = ?3",
            params![rating, enc_corrected, message_id],
        )?;
        Ok(n > 0)
    }

    // ------------------------------------------------------------------
    // Local Hybrid RAG (Documents + Chunks + FTS5 BM25 + Dense Vector RRF)
    // ------------------------------------------------------------------
    #[allow(clippy::too_many_arguments)]
    pub fn store_document_with_chunks(
        &self,
        name: &str,
        file_type: &str,
        size_bytes: u64,
        page_or_sheet_count: usize,
        needs_ocr: bool,
        legacy_font_converted: bool,
        chunks: &[TextChunk],
        embeddings: &[Vec<f32>],
    ) -> Result<LocalDocument, StorageError> {
        if chunks.len() != embeddings.len() {
            return Err(StorageError::Custom(
                "Chunks and embeddings count mismatch".to_string(),
            ));
        }
        let mut conn = self.connect()?;
        let tx = conn.transaction()?;
        let doc_id = Uuid::new_v4().to_string();
        let now = Utc::now().to_rfc3339();

        let enc_doc_name = self
            .vault
            .encrypt_text(name, &format!("documents:{}:name", doc_id))
            .map_err(|e| StorageError::Custom(e.to_string()))?;
        tx.execute(
            "INSERT INTO documents (id, name, file_type, size_bytes, chunk_count, page_or_sheet_count, needs_ocr, legacy_font_converted, created_at)
             VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9)",
            params![
                doc_id,
                enc_doc_name,
                file_type,
                size_bytes as i64,
                chunks.len() as i64,
                page_or_sheet_count as i64,
                needs_ocr as i64,
                legacy_font_converted as i64,
                now
            ],
        )?;

        for (chunk, emb) in chunks.iter().zip(embeddings.iter()) {
            let chunk_id = Uuid::new_v4().to_string();
            let folded = fold_vietnamese_accents(&chunk.text);
            let blind_fts = self.vault.blind_index_tokens(&folded).join(" ");
            let blob = vec_to_bytes(emb);
            let enc_chunk = self
                .vault
                .encrypt_text(&chunk.text, &format!("chunks:{}:content", chunk_id))
                .map_err(|e| StorageError::Custom(e.to_string()))?;
            tx.execute(
                "INSERT INTO chunks (id, doc_id, chunk_index, location, content, folded_content, embedding)
                 VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7)",
                params![
                    chunk_id,
                    doc_id,
                    chunk.index as i64,
                    chunk.location,
                    enc_chunk,
                    "",
                    blob
                ],
            )?;
            tx.execute(
                "INSERT INTO chunks_fts (chunk_id, doc_id, content, folded_content) VALUES (?1, ?2, ?3, ?4)",
                params![chunk_id, doc_id, "", blind_fts],
            )?;
        }
        tx.commit()?;

        Ok(LocalDocument {
            id: doc_id,
            name: name.to_string(),
            file_type: file_type.to_string(),
            size_bytes,
            chunk_count: chunks.len(),
            page_or_sheet_count,
            needs_ocr,
            legacy_font_converted,
            created_at: now,
        })
    }

    pub fn list_documents(&self) -> Result<Vec<LocalDocument>, StorageError> {
        let conn = self.connect()?;
        let mut stmt = conn.prepare(
            "SELECT id, name, file_type, size_bytes, chunk_count, page_or_sheet_count, needs_ocr, legacy_font_converted, created_at
             FROM documents ORDER BY created_at DESC",
        )?;
        let rows = stmt.query_map([], |r| {
            let id: String = r.get(0)?;
            let raw_name: String = r.get(1)?;
            let name = self
                .vault
                .decrypt_text(&raw_name, &format!("documents:{}:name", id));
            Ok(LocalDocument {
                id,
                name,
                file_type: r.get(2)?,
                size_bytes: r.get::<_, i64>(3)? as u64,
                chunk_count: r.get::<_, i64>(4)? as usize,
                page_or_sheet_count: r.get::<_, i64>(5)? as usize,
                needs_ocr: r.get::<_, i64>(6)? != 0,
                legacy_font_converted: r.get::<_, i64>(7)? != 0,
                created_at: r.get(8)?,
            })
        })?;
        let mut out = Vec::new();
        for item in rows {
            out.push(item?);
        }
        Ok(out)
    }

    pub fn delete_document(&self, doc_id: &str) -> Result<bool, StorageError> {
        let mut conn = self.connect()?;
        let tx = conn.transaction()?;
        tx.execute("DELETE FROM chunks_fts WHERE doc_id = ?1", params![doc_id])?;
        let n = tx.execute("DELETE FROM documents WHERE id = ?1", params![doc_id])?;
        tx.commit()?;
        Ok(n > 0)
    }

    /// Hybrid Search combining SQLite FTS5 Vietnamese accent-insensitive BM25 + Dense Cosine Similarity via RRF.
    pub fn hybrid_search(
        &self,
        query: &str,
        query_embedding: &[f32],
        top_k: usize,
    ) -> Result<Vec<RagSearchHit>, StorageError> {
        let conn = self.connect()?;
        let k_rrf: f32 = 60.0;
        let fetch_n = (top_k * 4).max(16);

        // 1. FTS5 Blind-Index BM25 Search (accent-insensitive & zero-plaintext on disk!)
        let folded_q = fold_vietnamese_accents(query);
        let fts_tokens: Vec<String> = self
            .vault
            .blind_index_tokens(&folded_q)
            .into_iter()
            .take(12)
            .map(|t| format!("\"{}\"", t))
            .collect();

        let mut bm25_ranks: HashMap<String, usize> = HashMap::new();
        if !fts_tokens.is_empty() {
            let match_expr = fts_tokens.join(" OR ");
            if let Ok(mut stmt) = conn.prepare(
                "SELECT chunk_id FROM chunks_fts WHERE chunks_fts MATCH ?1 ORDER BY bm25(chunks_fts) LIMIT ?2",
            ) {
                if let Ok(rows) = stmt.query_map(params![match_expr, fetch_n as i64], |r| r.get::<_, String>(0)) {
                    for (rank, cid) in rows.flatten().enumerate() {
                        bm25_ranks.insert(cid, rank + 1);
                    }
                }
            }
        }

        // 2. Dense Vector Cosine Search over local chunks
        let mut stmt = conn.prepare(
            "SELECT c.id, c.doc_id, d.name, c.location, c.content, c.embedding
             FROM chunks c JOIN documents d ON d.id = c.doc_id",
        )?;
        struct ChunkRow {
            id: String,
            doc_id: String,
            doc_name: String,
            location: String,
            content: String,
            sim: f32,
        }
        let mut scored: Vec<ChunkRow> = Vec::new();
        let rows = stmt.query_map([], |r| {
            let id: String = r.get(0)?;
            let doc_id: String = r.get(1)?;
            let raw_doc_name: String = r.get(2)?;
            let doc_name = self
                .vault
                .decrypt_text(&raw_doc_name, &format!("documents:{}:name", doc_id));
            let raw_content: String = r.get(4)?;
            let blob: Vec<u8> = r.get(5)?;
            let emb = bytes_to_vec(&blob);
            let sim = cosine_similarity(query_embedding, &emb);
            let content = self
                .vault
                .decrypt_text(&raw_content, &format!("chunks:{}:content", id));
            Ok(ChunkRow {
                id,
                doc_id,
                doc_name,
                location: r.get(3)?,
                content,
                sim,
            })
        })?;
        for row in rows {
            scored.push(row?);
        }
        scored.sort_by(|a, b| b.sim.partial_cmp(&a.sim).unwrap_or(std::cmp::Ordering::Equal));

        let mut vec_ranks: HashMap<String, usize> = HashMap::new();
        for (rank, row) in scored.iter().take(fetch_n).enumerate() {
            vec_ranks.insert(row.id.clone(), rank + 1);
        }

        // 3. Reciprocal Rank Fusion (RRF)
        let mut hits: Vec<RagSearchHit> = scored
            .into_iter()
            .filter_map(|row| {
                let b_rank = bm25_ranks.get(&row.id).copied();
                let v_rank = vec_ranks.get(&row.id).copied();
                if b_rank.is_none() && v_rank.is_none() {
                    return None;
                }
                let mut rrf = 0.0f32;
                if let Some(r) = b_rank {
                    rrf += 1.0 / (k_rrf + r as f32);
                }
                if let Some(r) = v_rank {
                    rrf += 1.0 / (k_rrf + r as f32);
                }
                Some(RagSearchHit {
                    chunk_id: row.id,
                    doc_id: row.doc_id,
                    doc_name: row.doc_name,
                    location: row.location,
                    text: row.content,
                    bm25_rank: b_rank,
                    vector_rank: v_rank,
                    rrf_score: rrf,
                })
            })
            .collect();

        hits.sort_by(|a, b| {
            b.rrf_score
                .partial_cmp(&a.rrf_score)
                .unwrap_or(std::cmp::Ordering::Equal)
        });
        hits.truncate(top_k);
        Ok(hits)
    }

    // ------------------------------------------------------------------
    // Personal Prompt Library (AES-256-GCM encrypted at rest)
    // ------------------------------------------------------------------
    pub fn upsert_personal_prompt(&self, item: &PromptItem) -> Result<PromptItem, StorageError> {
        let conn = self.connect()?;
        let id = if item.id.trim().is_empty() {
            Uuid::new_v4().to_string()
        } else {
            item.id.clone()
        };
        let now = Utc::now().to_rfc3339();
        let tags_json = serde_json::to_string(&item.tags)?;
        let enc_title = self
            .vault
            .encrypt_text(&item.title, &format!("personal_prompts:{}:title", id))
            .map_err(|e| StorageError::Custom(e.to_string()))?;
        let enc_content = self
            .vault
            .encrypt_text(&item.content, &format!("personal_prompts:{}:content", id))
            .map_err(|e| StorageError::Custom(e.to_string()))?;
        conn.execute(
            "INSERT INTO personal_prompts (id, title, department, content, tags_json, updated_at)
             VALUES (?1, ?2, ?3, ?4, ?5, ?6)
             ON CONFLICT(id) DO UPDATE SET title=excluded.title, department=excluded.department, content=excluded.content, tags_json=excluded.tags_json, updated_at=excluded.updated_at",
            params![id, enc_title, item.department, enc_content, tags_json, now],
        )?;
        Ok(PromptItem {
            id,
            source: "personal".to_string(),
            ..item.clone()
        })
    }

    pub fn list_personal_prompts(&self) -> Result<Vec<PromptItem>, StorageError> {
        let conn = self.connect()?;
        let mut stmt = conn.prepare(
            "SELECT id, title, department, content, tags_json FROM personal_prompts ORDER BY updated_at DESC",
        )?;
        let rows = stmt.query_map([], |r| {
            let id: String = r.get(0)?;
            let raw_title: String = r.get(1)?;
            let raw_content: String = r.get(3)?;
            let tags_s: String = r.get(4)?;
            let title = self
                .vault
                .decrypt_text(&raw_title, &format!("personal_prompts:{}:title", id));
            let content = self
                .vault
                .decrypt_text(&raw_content, &format!("personal_prompts:{}:content", id));
            Ok(PromptItem {
                id,
                title,
                department: r.get(2)?,
                content,
                tags: serde_json::from_str(&tags_s).unwrap_or_default(),
                source: "personal".to_string(),
            })
        })?;
        let mut out = Vec::new();
        for p in rows {
            out.push(p?);
        }
        Ok(out)
    }

    // ------------------------------------------------------------------
    // DPO Offline Retry Outbox (for Enterprise laptops without Wi-Fi)
    // ------------------------------------------------------------------
    pub fn enqueue_dpo_feedback(&self, payload: &DpoFeedbackPayload) -> Result<String, StorageError> {
        let conn = self.connect()?;
        let id = Uuid::new_v4().to_string();
        let now = Utc::now().to_rfc3339();
        let json = serde_json::to_string(payload)?;
        let enc_json = self
            .vault
            .encrypt_text(&json, &format!("dpo_outbox:{}", id))
            .map_err(|e| StorageError::Custom(e.to_string()))?;
        conn.execute(
            "INSERT INTO dpo_outbox (id, payload_json, created_at, attempts) VALUES (?1, ?2, ?3, 0)",
            params![id, enc_json, now],
        )?;
        Ok(id)
    }

    pub fn list_pending_dpo_outbox(&self) -> Result<Vec<(String, DpoFeedbackPayload)>, StorageError> {
        Ok(self
            .list_pending_dpo_outbox_with_attempts()?
            .into_iter()
            .map(|(id, payload, _)| (id, payload))
            .collect())
    }

    pub fn list_pending_dpo_outbox_with_attempts(
        &self,
    ) -> Result<Vec<(String, DpoFeedbackPayload, u32)>, StorageError> {
        let conn = self.connect()?;
        let mut stmt = conn.prepare(
            "SELECT id, payload_json, attempts FROM dpo_outbox ORDER BY created_at ASC LIMIT 50",
        )?;
        let rows = stmt.query_map([], |r| {
            Ok((
                r.get::<_, String>(0)?,
                r.get::<_, String>(1)?,
                r.get::<_, i64>(2)?.max(0) as u32,
            ))
        })?;
        let mut out = Vec::new();
        for item in rows {
            let (id, raw, attempts) = item?;
            let dec = self.vault.decrypt_text(&raw, &format!("dpo_outbox:{}", id));
            if let Ok(payload) = serde_json::from_str::<DpoFeedbackPayload>(&dec) {
                out.push((id, payload, attempts));
            } else {
                // Corrupt/undecryptable poison-pill row: clean it up so it never blocks outbox
                let _ = conn.execute("DELETE FROM dpo_outbox WHERE id = ?1", params![id]);
            }
        }
        Ok(out)
    }

    pub fn list_dpo_outbox_summaries(&self) -> Result<Vec<DpoOutboxItemSummary>, StorageError> {
        let conn = self.connect()?;
        let mut stmt = conn.prepare(
            "SELECT rowid, id, payload_json, created_at, attempts, last_error FROM dpo_outbox ORDER BY created_at ASC LIMIT 50",
        )?;
        let rows = stmt.query_map([], |r| {
            Ok((
                r.get::<_, i64>(0)?,
                r.get::<_, String>(1)?,
                r.get::<_, String>(2)?,
                r.get::<_, String>(3)?,
                r.get::<_, i64>(4)?,
                r.get::<_, Option<String>>(5)?,
            ))
        })?;
        let mut out = Vec::new();
        for item in rows {
            let (row_id, id, raw, created_at, attempts, last_error) = item?;
            let dec = self.vault.decrypt_text(&raw, &format!("dpo_outbox:{}", id));
            if let Ok(payload) = serde_json::from_str::<DpoFeedbackPayload>(&dec) {
                out.push(DpoOutboxItemSummary {
                    id: row_id,
                    created_at,
                    rating: payload.rating,
                    model: payload.model,
                    attempts,
                    last_error,
                });
            }
        }
        Ok(out)
    }

    pub fn increment_dpo_outbox_attempts(&self, id: &str) -> Result<u32, StorageError> {
        self.increment_dpo_outbox_attempts_with_error(id, None)
    }

    pub fn increment_dpo_outbox_attempts_with_error(
        &self,
        id: &str,
        last_error: Option<&str>,
    ) -> Result<u32, StorageError> {
        let conn = self.connect()?;
        conn.execute(
            "UPDATE dpo_outbox SET attempts = attempts + 1, last_error = COALESCE(?2, last_error) WHERE id = ?1",
            params![id, last_error],
        )?;
        let next: i64 = conn
            .query_row(
                "SELECT attempts FROM dpo_outbox WHERE id = ?1",
                params![id],
                |r| r.get(0),
            )
            .unwrap_or(0);
        Ok(next.max(0) as u32)
    }

    pub fn count_pending_dpo_outbox(&self) -> usize {
        self.connect()
            .and_then(|c| {
                c.query_row("SELECT COUNT(*) FROM dpo_outbox", [], |r| r.get::<_, i64>(0))
                    .map_err(StorageError::from)
            })
            .unwrap_or(0) as usize
    }

    pub fn remove_dpo_outbox_item(&self, id: &str) -> Result<(), StorageError> {
        let conn = self.connect()?;
        conn.execute("DELETE FROM dpo_outbox WHERE id = ?1", params![id])?;
        Ok(())
    }

    // ------------------------------------------------------------------
    // Key-Value Settings (fail-closed encryption for security-critical keys)
    // ------------------------------------------------------------------
    fn is_security_critical_setting(key: &str) -> bool {
        key == "office_bridge_token"
            || key == "enterprise_last_verified_epoch"
            || key.starts_with("pqc_pin:")
            || key.contains("token")
            || key.contains("secret")
    }

    pub fn get_setting(&self, key: &str) -> Option<String> {
        let conn = self.connect().ok()?;
        let raw: String = conn
            .query_row("SELECT value FROM kv_settings WHERE key = ?1", params![key], |r| r.get(0))
            .ok()?;
        let aad = format!("kv_settings:{}", key);
        if Self::is_security_critical_setting(key) {
            // P0-1: Fail closed — reject stripped `enc:v1:` prefix or tampered ciphertext!
            self.vault.decrypt_text_strict(&raw, &aad).ok()
        } else {
            Some(self.vault.decrypt_text(&raw, &aad))
        }
    }

    pub fn set_setting(&self, key: &str, value: &str) -> Result<(), StorageError> {
        let conn = self.connect()?;
        let stored = if Self::is_security_critical_setting(key) {
            self.vault
                .encrypt_text(value, &format!("kv_settings:{}", key))
                .map_err(|e| StorageError::Custom(e.to_string()))?
        } else {
            value.to_string()
        };
        conn.execute(
            "INSERT INTO kv_settings (key, value) VALUES (?1, ?2) ON CONFLICT(key) DO UPDATE SET value=excluded.value",
            params![key, stored],
        )?;
        Ok(())
    }

    pub fn delete_setting(&self, key: &str) -> Result<(), StorageError> {
        let conn = self.connect()?;
        conn.execute("DELETE FROM kv_settings WHERE key = ?1", params![key])?;
        Ok(())
    }

    pub fn clear_tofu_pqc_pin(&self, server_url: &str) -> Result<(), StorageError> {
        let pin_key = format!("pqc_pin:{}", org_profile_hash(server_url));
        self.delete_setting(&pin_key)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::embeddings::vietnamese_hashed_dense_vector;
    use tempfile::TempDir;

    #[test]
    fn test_dual_profile_isolation_and_remote_wipe() {
        let tmp = TempDir::new().unwrap();
        let personal = ProfileStorage::open_personal(tmp.path()).unwrap();
        let ent = ProfileStorage::open_enterprise(tmp.path(), "https://ai.congty.vn").unwrap();

        personal.create_session("Ghi chú cá nhân", AppMode::Personal, None, "qwen2.5:7b").unwrap();
        ent.create_session("Hợp đồng mật công ty", AppMode::Enterprise, Some("phap_che"), "micro-core-edge").unwrap();

        assert_eq!(personal.list_sessions(10).unwrap().len(), 1);
        assert_eq!(ent.list_sessions(10).unwrap().len(), 1);
        assert_ne!(personal.db_path(), ent.db_path());

        // Remote wipe deletes Enterprise profile without touching Personal profile!
        assert!(ProfileStorage::remote_wipe_enterprise_profile(tmp.path(), "https://ai.congty.vn").unwrap());
        assert!(!ent.db_path().exists());
        assert_eq!(personal.list_sessions(10).unwrap()[0].title, "Ghi chú cá nhân");
    }

    #[test]
    fn test_hybrid_rag_accent_insensitive_search() {
        let tmp = TempDir::new().unwrap();
        let store = ProfileStorage::open_personal(tmp.path()).unwrap();
        let chunks = vec![
            TextChunk {
                index: 0,
                location: "Trang 1".to_string(),
                text: "Điều 13. Bảo vệ dữ liệu cá nhân nhạy cảm bao gồm số CCCD và tài khoản ngân hàng.".to_string(),
            },
            TextChunk {
                index: 1,
                location: "Trang 2".to_string(),
                text: "Lịch nghỉ lễ Quốc khánh 2/9 của văn phòng chi nhánh Hà Nội.".to_string(),
            },
        ];
        let embs: Vec<Vec<f32>> = chunks
            .iter()
            .map(|c| vietnamese_hashed_dense_vector(&c.text, 384))
            .collect();
        store
            .store_document_with_chunks("NghiDinh13.pdf", "pdf", 1024, 2, false, false, &chunks, &embs)
            .unwrap();

        // Query without diacritics MUST find the Vietnamese Decree 13 chunk first
        let q = "bao ve du lieu ca nhan nhay cam cccd";
        let q_emb = vietnamese_hashed_dense_vector(q, 384);
        let hits = store.hybrid_search(q, &q_emb, 3).unwrap();
        assert!(!hits.is_empty());
        assert_eq!(hits[0].location, "Trang 1");
        assert!(hits[0].bm25_rank.is_some());
        assert!(hits[0].vector_rank.is_some());
    }

    #[test]
    fn test_aes256_gcm_vault_encrypts_sqlite_at_rest() {
        let tmp = TempDir::new().unwrap();
        let store = ProfileStorage::open_personal(tmp.path()).unwrap();
        let sess = store
            .create_session("Secret Chat", AppMode::Personal, None, "qwen2.5:7b")
            .unwrap();
        let secret_marker = "MAT_MA_HAU_LUONG_TU_SECRET_MARKER_998877";
        store
            .append_message(&sess.id, "user", secret_marker, None, &[], None, 0)
            .unwrap();

        // Reading through ProfileStorage decrypts transparently
        let msgs = store.get_messages(&sess.id).unwrap();
        assert_eq!(msgs.len(), 1);
        assert_eq!(msgs[0].content, secret_marker);

        // Raw SQLite column MUST be AES-256-GCM ciphertext (`enc:v1:...`), NEVER plaintext!
        let conn = Connection::open(store.db_path()).unwrap();
        let raw_db_val: String = conn
            .query_row("SELECT content FROM messages LIMIT 1", [], |r| r.get(0))
            .unwrap();
        assert!(LocalVaultCipher::is_encrypted(&raw_db_val));
        assert!(!raw_db_val.contains(secret_marker));

        // Ingest sensitive Vietnamese document -> verify ZERO plaintext in ENTIRE raw `evonet.db` file bytes
        // while accent-insensitive BM25 + Vector Hybrid RAG STILL finds it accurately!
        let doc_marker = "HOP_DONG_TUYET_MAT_NGHI_DINH_13_CHU_KY_LUONG_TU";
        let chunks = vec![TextChunk {
            index: 0,
            location: "Trang 1".to_string(),
            text: format!("Điều 9. Bảo mật {} và điều khoản thanh toán.", doc_marker),
        }];
        let embs = vec![vietnamese_hashed_dense_vector(&chunks[0].text, 384)];
        store
            .store_document_with_chunks("MatKhau.pdf", "pdf", 512, 1, false, false, &chunks, &embs)
            .unwrap();

        // Flush WAL into main DB file and scan raw bytes on disk
        let _ = conn.execute_batch("PRAGMA wal_checkpoint(TRUNCATE);");
        drop(conn);
        let raw_db_bytes = fs::read(store.db_path()).unwrap();
        let raw_lossy = String::from_utf8_lossy(&raw_db_bytes);
        assert!(
            !raw_lossy.contains(secret_marker),
            "Chat plaintext leaked into evonet.db file bytes!"
        );
        assert!(
            !raw_lossy.contains(doc_marker) && !raw_lossy.to_ascii_lowercase().contains("hop_dong_tuyet_mat"),
            "Document plaintext leaked into FTS5 or chunks table on disk!"
        );

        // Blind-index BM25 + vector search STILL retrieves and decrypts the document accurately!
        let q = "bao mat dieu khoan thanh toan";
        let hits = store
            .hybrid_search(q, &vietnamese_hashed_dense_vector(q, 384), 3)
            .unwrap();
        assert_eq!(hits.len(), 1);
        assert!(hits[0].bm25_rank.is_some());
        assert!(hits[0].text.contains(doc_marker));
    }

    #[test]
    fn test_p0_1_sensitive_kv_strict_decrypt_and_encrypted_personal_prompts() {
        let tmp = TempDir::new().unwrap();
        let store = ProfileStorage::open_personal(tmp.path()).unwrap();

        // 1. Personal prompts (title & content) MUST be AES-256-GCM encrypted at rest
        let saved = store
            .upsert_personal_prompt(&PromptItem {
                id: String::new(),
                title: "PROMPT_TITLE_BI_MAT_999".to_string(),
                department: "Pháp chế".to_string(),
                content: "PROMPT_CONTENT_BI_MAT_ND13_888".to_string(),
                tags: vec!["nd13".to_string()],
                source: "personal".to_string(),
            })
            .unwrap();
        let list = store.list_personal_prompts().unwrap();
        assert_eq!(list.len(), 1);
        assert_eq!(list[0].id, saved.id);
        assert_eq!(list[0].title, "PROMPT_TITLE_BI_MAT_999");
        assert_eq!(list[0].content, "PROMPT_CONTENT_BI_MAT_ND13_888");

        // 2. enterprise_last_verified_epoch, pqc_pin:*, office_bridge_token encrypted & strictly verified
        store
            .set_setting("enterprise_last_verified_epoch", "1770000000")
            .unwrap();
        store
            .set_setting("pqc_pin:org123", "aa|bb")
            .unwrap();
        assert_eq!(
            store.get_setting("enterprise_last_verified_epoch").as_deref(),
            Some("1770000000")
        );
        assert_eq!(store.get_setting("pqc_pin:org123").as_deref(), Some("aa|bb"));

        let conn = Connection::open(store.db_path()).unwrap();
        let raw_epoch: String = conn
            .query_row(
                "SELECT value FROM kv_settings WHERE key = 'enterprise_last_verified_epoch'",
                [],
                |r| r.get(0),
            )
            .unwrap();
        assert!(LocalVaultCipher::is_encrypted(&raw_epoch));
        let raw_prompt_title: String = conn
            .query_row("SELECT title FROM personal_prompts LIMIT 1", [], |r| r.get(0))
            .unwrap();
        let raw_prompt_content: String = conn
            .query_row("SELECT content FROM personal_prompts LIMIT 1", [], |r| r.get(0))
            .unwrap();
        assert!(LocalVaultCipher::is_encrypted(&raw_prompt_title));
        assert!(LocalVaultCipher::is_encrypted(&raw_prompt_content));

        // 3. Stripping `enc:v1:` from sensitive keys in SQLite MUST fail closed (`None`)
        conn.execute(
            "UPDATE kv_settings SET value = '9999999999' WHERE key = 'enterprise_last_verified_epoch'",
            [],
        )
        .unwrap();
        conn.execute(
            "UPDATE kv_settings SET value = 'evil_ed|evil_ml' WHERE key = 'pqc_pin:org123'",
            [],
        )
        .unwrap();
        drop(conn);

        assert!(
            store.get_setting("enterprise_last_verified_epoch").is_none(),
            "Stripped enc:v1: on enterprise_last_verified_epoch must fail closed"
        );
        assert!(
            store.get_setting("pqc_pin:org123").is_none(),
            "Stripped enc:v1: on pqc_pin:* must fail closed"
        );
    }
}
