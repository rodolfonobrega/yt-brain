pub mod embedding;
pub mod error;
pub mod models;
pub mod schema;

pub use embedding::{cosine_similarity, decode_f32_le, encode_f32_le, sha256_hex};
pub use error::{Result, StoreError};
pub use models::{
    ChatMessage, ChatSession, Chunk, NewChunk, NewTranscriptSegment, NewVideo, Project, SearchHit,
    Summary, SummaryKind, TranscriptSearchHit, TranscriptSegment, Video,
};

use std::path::Path;
use std::time::{SystemTime, UNIX_EPOCH};

use rusqlite::{params, Connection, OptionalExtension};

use crate::schema::SCHEMA_SQL;

/// Single-file embedded SQLite store with FTS5 full-text search and SHA-256 embedding cache.
pub struct Store {
    conn: Connection,
}

impl Store {
    /// Opens or creates a SQLite database at `path`, ensuring parent directories exist.
    pub fn open<P: AsRef<Path>>(path: P) -> Result<Self> {
        let path = path.as_ref();
        if let Some(parent) = path.parent() {
            if !parent.as_os_str().is_empty() {
                let _ = std::fs::create_dir_all(parent);
            }
        }
        let conn = Connection::open(path)?;
        let store = Self { conn };
        store.init()?;
        Ok(store)
    }

    /// Opens an ephemeral in-memory SQLite database (useful for tests and dry runs).
    pub fn open_in_memory() -> Result<Self> {
        let conn = Connection::open_in_memory()?;
        let store = Self { conn };
        store.init()?;
        Ok(store)
    }

    fn init(&self) -> Result<()> {
        self.conn.execute_batch(SCHEMA_SQL)?;
        // Safe migration: add session_id column to legacy chat_messages table if missing.
        let has_session_col: bool = self
            .conn
            .prepare("PRAGMA table_info(chat_messages)")?
            .query_map([], |row| row.get::<_, String>(1))?
            .filter_map(|r| r.ok())
            .any(|name| name == "session_id");
        if !has_session_col {
            self.conn
                .execute("ALTER TABLE chat_messages ADD COLUMN session_id TEXT", [])?;
        }
        let _ = self.conn.execute(
            "CREATE INDEX IF NOT EXISTS idx_chat_session ON chat_messages(session_id, id)",
            [],
        );
        // Safe migration: native local-agent session reuse metadata on chat_sessions.
        let session_cols: Vec<String> = self
            .conn
            .prepare("PRAGMA table_info(chat_sessions)")?
            .query_map([], |row| row.get::<_, String>(1))?
            .filter_map(|r| r.ok())
            .collect();
        for col in ["agent_session_id", "agent_kind", "last_source_hash"] {
            if !session_cols.iter().any(|c| c == col) {
                let _ = self
                    .conn
                    .execute(&format!("ALTER TABLE chat_sessions ADD COLUMN {col} TEXT"), []);
            }
        }
        Ok(())
    }

    /// Creates a new project using `name` to derive a URL-safe ID slug if needed.
    pub fn create_project(&self, name: &str, description: Option<&str>) -> Result<Project> {
        let id = slugify(name);
        self.create_project_with_id(&id, name, description)
    }

    /// Creates a new project with an explicit `id`.
    pub fn create_project_with_id(
        &self,
        id: &str,
        name: &str,
        description: Option<&str>,
    ) -> Result<Project> {
        let id = id.trim();
        let name = name.trim();
        if id.is_empty() || name.is_empty() {
            return Err(StoreError::InvalidInput(
                "project id and name must be non-empty".to_string(),
            ));
        }
        let created_at = now_unix();
        self.conn.execute(
            "INSERT INTO projects (id, name, description, created_at) VALUES (?1, ?2, ?3, ?4)",
            params![id, name, description, created_at],
        )?;
        Ok(Project {
            id: id.to_string(),
            name: name.to_string(),
            description: description.map(str::to_string),
            created_at,
        })
    }

    /// Returns all projects ordered by creation time ascending.
    pub fn list_projects(&self) -> Result<Vec<Project>> {
        let mut stmt = self.conn.prepare(
            "SELECT id, name, description, created_at FROM projects ORDER BY created_at ASC, id ASC",
        )?;
        let rows = stmt.query_map([], |row| {
            Ok(Project {
                id: row.get(0)?,
                name: row.get(1)?,
                description: row.get(2)?,
                created_at: row.get(3)?,
            })
        })?;
        Ok(rows.collect::<rusqlite::Result<Vec<_>>>()?)
    }

    /// Deletes a single video (and its transcripts, chunks, embeddings, and summary) from a project.
    pub fn delete_video(&self, project_id: &str, video_id: &str) -> Result<bool> {
        let tx = self.conn.unchecked_transaction()?;
        tx.execute(
            "DELETE FROM transcript_segments WHERE project_id = ?1 AND video_id = ?2",
            params![project_id, video_id],
        )?;
        tx.execute(
            "DELETE FROM chunks WHERE project_id = ?1 AND video_id = ?2",
            params![project_id, video_id],
        )?;
        tx.execute(
            "DELETE FROM summaries WHERE project_id = ?1 AND video_id = ?2",
            params![project_id, video_id],
        )?;
        let deleted = tx.execute(
            "DELETE FROM videos WHERE project_id = ?1 AND video_id = ?2",
            params![project_id, video_id],
        )?;
        tx.commit()?;
        Ok(deleted > 0)
    }

    /// Returns video counts keyed by `project_id`.
    pub fn count_videos_by_project(&self) -> Result<std::collections::HashMap<String, usize>> {
        let mut stmt = self
            .conn
            .prepare("SELECT project_id, COUNT(*) FROM videos GROUP BY project_id")?;
        let mut map = std::collections::HashMap::new();
        let rows = stmt.query_map([], |row| {
            let pid: String = row.get(0)?;
            let count: i64 = row.get(1)?;
            Ok((pid, count.max(0) as usize))
        })?;
        for r in rows {
            let (pid, count) = r?;
            map.insert(pid, count);
        }
        Ok(map)
    }

    /// Fetches a project by `id`.
    pub fn get_project(&self, id: &str) -> Result<Option<Project>> {
        let mut stmt = self
            .conn
            .prepare("SELECT id, name, description, created_at FROM projects WHERE id = ?1")?;
        Ok(stmt
            .query_row(params![id], |row| {
                Ok(Project {
                    id: row.get(0)?,
                    name: row.get(1)?,
                    description: row.get(2)?,
                    created_at: row.get(3)?,
                })
            })
            .optional()?)
    }

    /// Renames a project. Returns `true` if a row was updated.
    pub fn rename_project(&self, id: &str, name: &str) -> Result<bool> {
        let updated = self
            .conn
            .execute("UPDATE projects SET name = ?1 WHERE id = ?2", params![name, id])?;
        Ok(updated > 0)
    }

    /// Deletes a project and cascades deletion to its videos, segments, chunks, embeddings,
    /// summaries, and chat messages.
    pub fn delete_project(&self, id: &str) -> Result<bool> {
        let deleted = self
            .conn
            .execute("DELETE FROM projects WHERE id = ?1", params![id])?;
        Ok(deleted > 0)
    }

    /// Inserts or updates a video within a project.
    pub fn save_video(&self, project_id: &str, video: &NewVideo) -> Result<Video> {
        if self.get_project(project_id)?.is_none() {
            return Err(StoreError::NotFound(format!("project '{project_id}'")));
        }
        let created_at = now_unix();
        self.conn.execute(
            r#"
            INSERT INTO videos (project_id, video_id, title, channel, duration_secs, url, created_at)
            VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7)
            ON CONFLICT(project_id, video_id) DO UPDATE SET
                title = excluded.title,
                channel = excluded.channel,
                duration_secs = excluded.duration_secs,
                url = excluded.url
            "#,
            params![
                project_id,
                video.video_id,
                video.title,
                video.channel,
                video.duration_secs,
                video.url,
                created_at
            ],
        )?;
        let mut stmt = self.conn.prepare(
            "SELECT id, project_id, video_id, title, channel, duration_secs, url, created_at
             FROM videos WHERE project_id = ?1 AND video_id = ?2",
        )?;
        Ok(stmt.query_row(params![project_id, video.video_id], |row| {
            Ok(Video {
                id: row.get(0)?,
                project_id: row.get(1)?,
                video_id: row.get(2)?,
                title: row.get(3)?,
                channel: row.get(4)?,
                duration_secs: row.get(5)?,
                url: row.get(6)?,
                created_at: row.get(7)?,
            })
        })?)
    }

    /// Lists videos in a project ordered by insertion order.
    pub fn list_videos(&self, project_id: &str) -> Result<Vec<Video>> {
        let mut stmt = self.conn.prepare(
            "SELECT id, project_id, video_id, title, channel, duration_secs, url, created_at
             FROM videos WHERE project_id = ?1 ORDER BY id ASC",
        )?;
        let rows = stmt.query_map(params![project_id], |row| {
            Ok(Video {
                id: row.get(0)?,
                project_id: row.get(1)?,
                video_id: row.get(2)?,
                title: row.get(3)?,
                channel: row.get(4)?,
                duration_secs: row.get(5)?,
                url: row.get(6)?,
                created_at: row.get(7)?,
            })
        })?;
        Ok(rows.collect::<rusqlite::Result<Vec<_>>>()?)
    }


    /// Replaces transcript segments for `(project_id, video_id)` inside a transaction.
    pub fn save_transcript_segments(
        &self,
        project_id: &str,
        video_id: &str,
        segments: &[NewTranscriptSegment],
    ) -> Result<usize> {
        let tx = self.conn.unchecked_transaction()?;
        tx.execute(
            "DELETE FROM transcript_segments WHERE project_id = ?1 AND video_id = ?2",
            params![project_id, video_id],
        )?;
        {
            let mut stmt = tx.prepare(
                "INSERT INTO transcript_segments (project_id, video_id, seq, start_secs, duration_secs, text)
                 VALUES (?1, ?2, ?3, ?4, ?5, ?6)",
            )?;
            for (idx, seg) in segments.iter().enumerate() {
                stmt.execute(params![
                    project_id,
                    video_id,
                    idx as i64,
                    seg.start_secs,
                    seg.duration_secs,
                    seg.text
                ])?;
            }
        }
        tx.commit()?;
        Ok(segments.len())
    }

    /// Fetches transcript segments for `(project_id, video_id)` in sequence order.
    pub fn get_transcript_segments(
        &self,
        project_id: &str,
        video_id: &str,
    ) -> Result<Vec<TranscriptSegment>> {
        let mut stmt = self.conn.prepare(
            "SELECT id, project_id, video_id, seq, start_secs, duration_secs, text
             FROM transcript_segments
             WHERE project_id = ?1 AND video_id = ?2
             ORDER BY seq ASC",
        )?;
        let rows = stmt.query_map(params![project_id, video_id], |row| {
            Ok(TranscriptSegment {
                id: row.get(0)?,
                project_id: row.get(1)?,
                video_id: row.get(2)?,
                seq: row.get(3)?,
                start_secs: row.get(4)?,
                duration_secs: row.get(5)?,
                text: row.get(6)?,
            })
        })?;
        Ok(rows.collect::<rusqlite::Result<Vec<_>>>()?)
    }


    /// Replaces chunks for `(project_id, video_id)`, computing SHA-256 `content_hash` for each.
    /// FTS5 triggers keep `chunks_fts` synchronized automatically.
    pub fn save_chunks(
        &self,
        project_id: &str,
        video_id: &str,
        chunks: &[NewChunk],
    ) -> Result<Vec<Chunk>> {
        let tx = self.conn.unchecked_transaction()?;
        tx.execute(
            "DELETE FROM chunks WHERE project_id = ?1 AND video_id = ?2",
            params![project_id, video_id],
        )?;
        let mut out = Vec::with_capacity(chunks.len());
        {
            let mut stmt = tx.prepare(
                "INSERT INTO chunks (project_id, video_id, chunk_index, start_secs, end_secs, text, content_hash)
                 VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7)",
            )?;
            for ch in chunks {
                let hash = sha256_hex(&ch.text);
                stmt.execute(params![
                    project_id,
                    video_id,
                    ch.chunk_index as i64,
                    ch.start_secs,
                    ch.end_secs,
                    ch.text,
                    hash
                ])?;
                let id = tx.last_insert_rowid();
                out.push(Chunk {
                    id,
                    project_id: project_id.to_string(),
                    video_id: video_id.to_string(),
                    chunk_index: ch.chunk_index,
                    start_secs: ch.start_secs,
                    end_secs: ch.end_secs,
                    text: ch.text.clone(),
                    content_hash: hash,
                });
            }
        }
        tx.commit()?;
        Ok(out)
    }

    /// Returns all chunks belonging to a project ordered by video and chunk index.
    pub fn get_chunks_for_project(&self, project_id: &str) -> Result<Vec<Chunk>> {
        let mut stmt = self.conn.prepare(
            "SELECT id, project_id, video_id, chunk_index, start_secs, end_secs, text, content_hash
             FROM chunks WHERE project_id = ?1 ORDER BY video_id ASC, chunk_index ASC",
        )?;
        let rows = stmt.query_map(params![project_id], map_chunk_row)?;
        Ok(rows.collect::<rusqlite::Result<Vec<_>>>()?)
    }


    /// Returns all chunks for a specific video in a project.
    pub fn get_chunks_for_video(&self, project_id: &str, video_id: &str) -> Result<Vec<Chunk>> {
        let mut stmt = self.conn.prepare(
            "SELECT id, project_id, video_id, chunk_index, start_secs, end_secs, text, content_hash
             FROM chunks WHERE project_id = ?1 AND video_id = ?2 ORDER BY chunk_index ASC",
        )?;
        let rows = stmt.query_map(params![project_id, video_id], map_chunk_row)?;
        Ok(rows.collect::<rusqlite::Result<Vec<_>>>()?)
    }


    /// Looks up a cached embedding vector by `(model, content_hash)`.
    /// Enables skipping redundant embedding API calls for identical text chunks.
    pub fn lookup_embedding_by_hash(
        &self,
        model: &str,
        content_hash: &str,
    ) -> Result<Option<Vec<f32>>> {
        let mut stmt = self.conn.prepare(
            "SELECT vector FROM embeddings WHERE model = ?1 AND content_hash = ?2 LIMIT 1",
        )?;
        let blob: Option<Vec<u8>> = stmt
            .query_row(params![model, content_hash], |row| row.get(0))
            .optional()?;
        match blob {
            Some(bytes) => Ok(Some(decode_f32_le(&bytes)?)),
            None => Ok(None),
        }
    }

    /// Inserts or updates an embedding vector for `(chunk_id, model)`.
    pub fn upsert_embedding(
        &self,
        chunk_id: i64,
        model: &str,
        content_hash: &str,
        vector: &[f32],
    ) -> Result<()> {
        let blob = encode_f32_le(vector);
        let dim = vector.len() as i64;
        let created_at = now_unix();
        self.conn.execute(
            r#"
            INSERT INTO embeddings (chunk_id, model, content_hash, dim, vector, created_at)
            VALUES (?1, ?2, ?3, ?4, ?5, ?6)
            ON CONFLICT(chunk_id, model) DO UPDATE SET
                content_hash = excluded.content_hash,
                dim = excluded.dim,
                vector = excluded.vector,
                created_at = excluded.created_at
            "#,
            params![chunk_id, model, content_hash, dim, blob, created_at],
        )?;
        Ok(())
    }

    /// Performs exact brute-force cosine similarity search over embeddings for a project & model.
    /// Fast for local single-user collections (tens of thousands of chunks).
    pub fn search_embeddings(
        &self,
        project_id: &str,
        model: &str,
        query_vec: &[f32],
        limit: usize,
    ) -> Result<Vec<SearchHit>> {
        if limit == 0 || query_vec.is_empty() {
            return Ok(Vec::new());
        }
        let mut stmt = self.conn.prepare(
            r#"
            SELECT c.id, c.project_id, c.video_id, c.chunk_index, c.start_secs, c.end_secs, c.text, e.vector
            FROM embeddings e
            JOIN chunks c ON c.id = e.chunk_id
            WHERE c.project_id = ?1 AND e.model = ?2
            "#,
        )?;
        let rows = stmt.query_map(params![project_id, model], |row| {
            let blob: Vec<u8> = row.get(7)?;
            Ok((
                row.get::<_, i64>(0)?,
                row.get::<_, String>(1)?,
                row.get::<_, String>(2)?,
                row.get::<_, i64>(3)? as usize,
                row.get::<_, f64>(4)?,
                row.get::<_, f64>(5)?,
                row.get::<_, String>(6)?,
                blob,
            ))
        })?;

        let mut hits = Vec::new();
        for row in rows {
            let (chunk_id, pid, vid, chunk_index, start_secs, end_secs, text, blob) = row?;
            let vec = decode_f32_le(&blob)?;
            if vec.len() != query_vec.len() {
                return Err(StoreError::DimensionMismatch {
                    expected: query_vec.len(),
                    got: vec.len(),
                });
            }
            let score = cosine_similarity(query_vec, &vec);
            hits.push(SearchHit {
                chunk_id,
                project_id: pid,
                video_id: vid,
                chunk_index,
                start_secs,
                end_secs,
                text,
                score,
            });
        }

        hits.sort_by(|a, b| b.score.total_cmp(&a.score));
        hits.truncate(limit);
        Ok(hits)
    }

    /// Performs FTS5 BM25 keyword search over chunks in a project.
    /// Higher returned `score` means better relevance (`-bm25(...)`).
    pub fn search_fts(&self, project_id: &str, query: &str, limit: usize) -> Result<Vec<SearchHit>> {
        if limit == 0 {
            return Ok(Vec::new());
        }
        let Some(fts_query) = sanitize_fts_query(query) else {
            return Ok(Vec::new());
        };
        let mut stmt = self.conn.prepare(
            r#"
            SELECT c.id, c.project_id, c.video_id, c.chunk_index, c.start_secs, c.end_secs, c.text,
                   -bm25(chunks_fts) AS rank_score
            FROM chunks_fts
            JOIN chunks c ON c.id = chunks_fts.rowid
            WHERE chunks_fts MATCH ?1 AND c.project_id = ?2
            ORDER BY bm25(chunks_fts) ASC
            LIMIT ?3
            "#,
        )?;
        let rows = stmt.query_map(params![fts_query, project_id, limit as i64], |row| {
            Ok(SearchHit {
                chunk_id: row.get(0)?,
                project_id: row.get(1)?,
                video_id: row.get(2)?,
                chunk_index: row.get::<_, i64>(3)? as usize,
                start_secs: row.get(4)?,
                end_secs: row.get(5)?,
                text: row.get(6)?,
                score: row.get::<_, f64>(7)? as f32,
            })
        })?;
        Ok(rows.collect::<rusqlite::Result<Vec<_>>>()?)
    }


    /// Saves a per-video or cross-video consolidated summary.
    pub fn save_summary(
        &self,
        project_id: &str,
        video_id: Option<&str>,
        kind: SummaryKind,
        model: &str,
        content: &str,
    ) -> Result<Summary> {
        let created_at = now_unix();
        self.conn.execute(
            "INSERT INTO summaries (project_id, video_id, kind, model, content, created_at)
             VALUES (?1, ?2, ?3, ?4, ?5, ?6)",
            params![project_id, video_id, kind.as_str(), model, content, created_at],
        )?;
        let id = self.conn.last_insert_rowid();
        Ok(Summary {
            id,
            project_id: project_id.to_string(),
            video_id: video_id.map(str::to_string),
            kind,
            model: model.to_string(),
            content: content.to_string(),
            created_at,
        })
    }

    /// Returns the most recent summary for a specific video in a project.
    pub fn get_video_summary(&self, project_id: &str, video_id: &str) -> Result<Option<Summary>> {
        let mut stmt = self.conn.prepare(
            "SELECT id, project_id, video_id, kind, model, content, created_at
             FROM summaries
             WHERE project_id = ?1 AND video_id = ?2 AND kind = 'video'
             ORDER BY id DESC LIMIT 1",
        )?;
        Ok(stmt
            .query_row(params![project_id, video_id], map_summary_row)
            .optional()?)
    }

    /// Returns the most recent cross-video consolidated summary for a project.
    pub fn get_project_summary(&self, project_id: &str) -> Result<Option<Summary>> {
        let mut stmt = self.conn.prepare(
            "SELECT id, project_id, video_id, kind, model, content, created_at
             FROM summaries
             WHERE project_id = ?1 AND kind = 'consolidated'
             ORDER BY id DESC LIMIT 1",
        )?;
        Ok(stmt
            .query_row(params![project_id], map_summary_row)
            .optional()?)
    }

    /// Lists all summaries recorded for a project.
    pub fn list_summaries(&self, project_id: &str) -> Result<Vec<Summary>> {
        let mut stmt = self.conn.prepare(
            "SELECT id, project_id, video_id, kind, model, content, created_at
             FROM summaries WHERE project_id = ?1 ORDER BY id ASC",
        )?;
        let rows = stmt.query_map(params![project_id], map_summary_row)?;
        Ok(rows.collect::<rusqlite::Result<Vec<_>>>()?)
    }


    /// Appends a message to project-level RAG chat memory.
    pub fn append_chat_message(
        &self,
        project_id: &str,
        role: &str,
        content: &str,
    ) -> Result<ChatMessage> {
        let created_at = now_unix();
        self.conn.execute(
            "INSERT INTO chat_messages (project_id, role, content, created_at)
             VALUES (?1, ?2, ?3, ?4)",
            params![project_id, role, content, created_at],
        )?;
        let id = self.conn.last_insert_rowid();
        Ok(ChatMessage {
            id,
            project_id: project_id.to_string(),
            role: role.to_string(),
            content: content.to_string(),
            created_at,
        })
    }

    /// Lists project-level RAG chat messages in chronological order.
    pub fn list_chat_messages(&self, project_id: &str) -> Result<Vec<ChatMessage>> {
        let mut stmt = self.conn.prepare(
            "SELECT id, project_id, role, content, created_at
             FROM chat_messages WHERE project_id = ?1 ORDER BY id ASC",
        )?;
        let rows = stmt.query_map(params![project_id], |row| {
            Ok(ChatMessage {
                id: row.get(0)?,
                project_id: row.get(1)?,
                role: row.get(2)?,
                content: row.get(3)?,
                created_at: row.get(4)?,
            })
        })?;
        Ok(rows.collect::<rusqlite::Result<Vec<_>>>()?)
    }


    /// Deletes all chat messages for a project and resets native agent session metadata.
    pub fn clear_chat_history(&self, project_id: &str) -> Result<usize> {
        let deleted = self.conn.execute(
            "DELETE FROM chat_messages WHERE project_id = ?1",
            params![project_id],
        )?;
        let _ = self.conn.execute(
            "UPDATE chat_sessions
             SET agent_kind = NULL, agent_session_id = NULL, last_source_hash = NULL
             WHERE project_id = ?1",
            params![project_id],
        );
        Ok(deleted)
    }

    /// Deletes all messages in a single chat session and resets its native agent session metadata.
    pub fn clear_session_messages(&self, session_id: &str) -> Result<usize> {
        let deleted = self.conn.execute(
            "DELETE FROM chat_messages WHERE session_id = ?1",
            params![session_id],
        )?;
        let _ = self.conn.execute(
            "UPDATE chat_sessions
             SET agent_kind = NULL, agent_session_id = NULL, last_source_hash = NULL
             WHERE id = ?1",
            params![session_id],
        );
        Ok(deleted)
    }

    // ---- Multiple named chat sessions (ChatGPT-style) ----

    /// Creates a new named chat session inside a project.
    pub fn create_chat_session(&self, project_id: &str, title: &str) -> Result<ChatSession> {
        let now = now_unix();
        let clean = title.trim();
        let final_title = if clean.is_empty() { "New chat" } else { clean };
        let id = format!("chat-{}-{}", now, now_nanos());
        self.conn.execute(
            "INSERT INTO chat_sessions (id, project_id, title, created_at, updated_at)
             VALUES (?1, ?2, ?3, ?4, ?5)",
            params![id, project_id, final_title, now, now],
        )?;
        Ok(ChatSession {
            id,
            project_id: project_id.to_string(),
            title: final_title.to_string(),
            created_at: now,
            updated_at: now,
        })
    }

    /// Lists all chat sessions for a project ordered by most recently updated first.
    /// Automatically migrates any legacy session-less messages into a "Previous chat" session.
    pub fn list_chat_sessions(&self, project_id: &str) -> Result<Vec<ChatSession>> {
        let legacy_count: i64 = self.conn.query_row(
            "SELECT COUNT(*) FROM chat_messages WHERE project_id = ?1 AND session_id IS NULL",
            params![project_id],
            |row| row.get(0),
        )?;
        if legacy_count > 0 {
            let migrated = self.create_chat_session(project_id, "Previous chat")?;
            self.conn.execute(
                "UPDATE chat_messages SET session_id = ?1 WHERE project_id = ?2 AND session_id IS NULL",
                params![migrated.id, project_id],
            )?;
        }
        let mut stmt = self.conn.prepare(
            "SELECT id, project_id, title, created_at, updated_at
             FROM chat_sessions WHERE project_id = ?1
             ORDER BY updated_at DESC, created_at DESC",
        )?;
        let rows = stmt.query_map(params![project_id], |row| {
            Ok(ChatSession {
                id: row.get(0)?,
                project_id: row.get(1)?,
                title: row.get(2)?,
                created_at: row.get(3)?,
                updated_at: row.get(4)?,
            })
        })?;
        Ok(rows.collect::<rusqlite::Result<Vec<_>>>()?)
    }

    /// Renames a chat session.
    pub fn rename_chat_session(&self, session_id: &str, title: &str) -> Result<bool> {
        let clean = title.trim();
        if clean.is_empty() {
            return Err(StoreError::InvalidInput("session title cannot be empty".into()));
        }
        let changed = self.conn.execute(
            "UPDATE chat_sessions SET title = ?1, updated_at = ?2 WHERE id = ?3",
            params![clean, now_unix(), session_id],
        )?;
        Ok(changed > 0)
    }

    /// Deletes a chat session and its messages.
    pub fn delete_chat_session(&self, session_id: &str) -> Result<bool> {
        self.conn.execute(
            "DELETE FROM chat_messages WHERE session_id = ?1",
            params![session_id],
        )?;
        let changed = self.conn.execute(
            "DELETE FROM chat_sessions WHERE id = ?1",
            params![session_id],
        )?;
        Ok(changed > 0)
    }

    /// Appends a message to a specific chat session and bumps its `updated_at`.
    pub fn append_session_message(
        &self,
        project_id: &str,
        session_id: &str,
        role: &str,
        content: &str,
    ) -> Result<ChatMessage> {
        let now = now_unix();
        self.conn.execute(
            "INSERT INTO chat_messages (project_id, session_id, role, content, created_at)
             VALUES (?1, ?2, ?3, ?4, ?5)",
            params![project_id, session_id, role, content, now],
        )?;
        let id = self.conn.last_insert_rowid();
        let _ = self.conn.execute(
            "UPDATE chat_sessions SET updated_at = ?1 WHERE id = ?2",
            params![now, session_id],
        );
        Ok(ChatMessage {
            id,
            project_id: project_id.to_string(),
            role: role.to_string(),
            content: content.to_string(),
            created_at: now,
        })
    }

    /// Lists messages belonging to a specific chat session in chronological order.
    pub fn list_session_messages(&self, session_id: &str) -> Result<Vec<ChatMessage>> {
        let mut stmt = self.conn.prepare(
            "SELECT id, project_id, role, content, created_at
             FROM chat_messages WHERE session_id = ?1 ORDER BY id ASC",
        )?;
        let rows = stmt.query_map(params![session_id], |row| {
            Ok(ChatMessage {
                id: row.get(0)?,
                project_id: row.get(1)?,
                role: row.get(2)?,
                content: row.get(3)?,
                created_at: row.get(4)?,
            })
        })?;
        Ok(rows.collect::<rusqlite::Result<Vec<_>>>()?)
    }

    /// Reads persisted native agent session metadata `(agent_kind, agent_session_id, last_source_hash)`.
    pub fn get_chat_session_agent_state(
        &self,
        session_id: &str,
    ) -> Result<Option<(Option<String>, Option<String>, Option<String>)>> {
        let row = self
            .conn
            .query_row(
                "SELECT agent_kind, agent_session_id, last_source_hash
                 FROM chat_sessions WHERE id = ?1",
                params![session_id],
                |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)),
            )
            .optional()?;
        Ok(row)
    }

    /// Updates persisted native agent session metadata for follow-up reuse without resending transcripts.
    pub fn set_chat_session_agent_state(
        &self,
        session_id: &str,
        agent_kind: Option<&str>,
        agent_session_id: Option<&str>,
        last_source_hash: Option<&str>,
    ) -> Result<()> {
        self.conn.execute(
            "UPDATE chat_sessions
             SET agent_kind = ?1, agent_session_id = ?2, last_source_hash = ?3
             WHERE id = ?4",
            params![agent_kind, agent_session_id, last_source_hash, session_id],
        )?;
        Ok(())
    }

    // ---- Move / Copy video between projects (reusing transcripts, chunks, embeddings) ----

    /// Copies a video along with its transcript segments, chunks, and cached embeddings
    /// into `target_project_id`. Returns `Ok(false)` if already present in target.
    pub fn copy_video_to_project(
        &self,
        source_project_id: &str,
        video_id: &str,
        target_project_id: &str,
    ) -> Result<bool> {
        if source_project_id == target_project_id {
            return Ok(false);
        }
        let exists: i64 = self.conn.query_row(
            "SELECT COUNT(*) FROM videos WHERE project_id = ?1 AND video_id = ?2",
            params![target_project_id, video_id],
            |r| r.get(0),
        )?;
        if exists > 0 {
            return Ok(false);
        }
        let row: Option<(String, Option<String>, Option<i64>, String)> = self
            .conn
            .query_row(
                "SELECT title, channel, duration_secs, url FROM videos WHERE project_id = ?1 AND video_id = ?2",
                params![source_project_id, video_id],
                |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?)),
            )
            .optional()?;
        let Some((title, channel, duration_secs, url)) = row else {
            return Err(StoreError::InvalidInput("source video not found".into()));
        };

        let tx = self.conn.unchecked_transaction()?;
        tx.execute(
            "INSERT INTO videos (project_id, video_id, title, channel, duration_secs, url, created_at)
             VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7)",
            params![target_project_id, video_id, title, channel, duration_secs, url, now_unix()],
        )?;
        tx.execute(
            "INSERT INTO transcript_segments (project_id, video_id, seq, start_secs, duration_secs, text)
             SELECT ?1, video_id, seq, start_secs, duration_secs, text
             FROM transcript_segments WHERE project_id = ?2 AND video_id = ?3 ORDER BY seq ASC",
            params![target_project_id, source_project_id, video_id],
        )?;
        tx.execute(
            "INSERT INTO chunks (project_id, video_id, chunk_index, start_secs, end_secs, text, content_hash)
             SELECT ?1, video_id, chunk_index, start_secs, end_secs, text, content_hash
             FROM chunks WHERE project_id = ?2 AND video_id = ?3 ORDER BY chunk_index ASC",
            params![target_project_id, source_project_id, video_id],
        )?;
        // Copy cached embeddings matching content_hash + chunk_index
        tx.execute(
            "INSERT OR IGNORE INTO embeddings (chunk_id, model, content_hash, dim, vector, created_at)
             SELECT nc.id, e.model, e.content_hash, e.dim, e.vector, e.created_at
             FROM embeddings e
             JOIN chunks oc ON oc.id = e.chunk_id
             JOIN chunks nc ON nc.project_id = ?1 AND nc.video_id = ?2 AND nc.chunk_index = oc.chunk_index
             WHERE oc.project_id = ?3 AND oc.video_id = ?2",
            params![target_project_id, video_id, source_project_id],
        )?;
        tx.commit()?;
        Ok(true)
    }

    /// Moves a video from `source_project_id` to `target_project_id`, reusing all indexed data.
    pub fn move_video_to_project(
        &self,
        source_project_id: &str,
        video_id: &str,
        target_project_id: &str,
    ) -> Result<bool> {
        if source_project_id == target_project_id {
            return Ok(false);
        }
        let _ = self.copy_video_to_project(source_project_id, video_id, target_project_id)?;
        self.delete_video(source_project_id, video_id)
    }

    // ---- Project-wide transcript keyword search (no AI call) ----

    /// Searches all indexed transcript chunks in a project using FTS5 and returns hits with video titles.
    pub fn search_transcripts_in_project(
        &self,
        project_id: &str,
        query: &str,
        limit: usize,
    ) -> Result<Vec<TranscriptSearchHit>> {
        let hits = self.search_fts(project_id, query, limit)?;
        if hits.is_empty() {
            return Ok(Vec::new());
        }
        let videos = self.list_videos(project_id)?;
        let title_map: std::collections::HashMap<String, String> =
            videos.into_iter().map(|v| (v.video_id, v.title)).collect();
        Ok(hits
            .into_iter()
            .map(|h| {
                let video_title = title_map
                    .get(&h.video_id)
                    .cloned()
                    .unwrap_or_else(|| "Video".to_string());
                TranscriptSearchHit {
                    video_id: h.video_id,
                    video_title,
                    start_secs: h.start_secs,
                    end_secs: h.end_secs,
                    text: h.text,
                }
            })
            .collect())
    }

    // ---- Tags & personal notes per video ----

    pub fn get_video_note(&self, project_id: &str, video_id: &str) -> Result<String> {
        let note: Option<String> = self
            .conn
            .query_row(
                "SELECT content FROM video_notes WHERE project_id = ?1 AND video_id = ?2",
                params![project_id, video_id],
                |r| r.get(0),
            )
            .optional()?;
        Ok(note.unwrap_or_default())
    }

    pub fn set_video_note(&self, project_id: &str, video_id: &str, content: &str) -> Result<()> {
        let trimmed = content.trim();
        if trimmed.is_empty() {
            self.conn.execute(
                "DELETE FROM video_notes WHERE project_id = ?1 AND video_id = ?2",
                params![project_id, video_id],
            )?;
        } else {
            self.conn.execute(
                "INSERT INTO video_notes (project_id, video_id, content, updated_at)
                 VALUES (?1, ?2, ?3, ?4)
                 ON CONFLICT(project_id, video_id) DO UPDATE SET content = excluded.content, updated_at = excluded.updated_at",
                params![project_id, video_id, trimmed, now_unix()],
            )?;
        }
        Ok(())
    }

    pub fn list_video_tags(&self, project_id: &str, video_id: &str) -> Result<Vec<String>> {
        let mut stmt = self.conn.prepare(
            "SELECT tag FROM video_tags WHERE project_id = ?1 AND video_id = ?2 ORDER BY tag ASC",
        )?;
        let rows = stmt.query_map(params![project_id, video_id], |r| r.get(0))?;
        Ok(rows.collect::<rusqlite::Result<Vec<_>>>()?)
    }

    pub fn set_video_tags(
        &self,
        project_id: &str,
        video_id: &str,
        tags: &[String],
    ) -> Result<()> {
        let tx = self.conn.unchecked_transaction()?;
        tx.execute(
            "DELETE FROM video_tags WHERE project_id = ?1 AND video_id = ?2",
            params![project_id, video_id],
        )?;
        for tag in tags {
            let clean = tag.trim().to_lowercase();
            if !clean.is_empty() {
                tx.execute(
                    "INSERT OR IGNORE INTO video_tags (project_id, video_id, tag) VALUES (?1, ?2, ?3)",
                    params![project_id, video_id, clean],
                )?;
            }
        }
        tx.commit()?;
        Ok(())
    }

    // ---- Safe SQLite backup ----

    /// Exports a consistent snapshot of the SQLite database using `VACUUM INTO`.
    pub fn backup_to_path(&self, dest: &Path) -> Result<()> {
        if dest.exists() {
            let _ = std::fs::remove_file(dest);
        }
        let dest_str = dest.to_string_lossy().replace('\'', "''");
        self.conn
            .execute_batch(&format!("VACUUM INTO '{dest_str}';"))?;
        Ok(())
    }
}

fn now_nanos() -> u128 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.subsec_nanos() as u128)
        .unwrap_or(0)
}

fn map_chunk_row(row: &rusqlite::Row<'_>) -> rusqlite::Result<Chunk> {
    Ok(Chunk {
        id: row.get(0)?,
        project_id: row.get(1)?,
        video_id: row.get(2)?,
        chunk_index: row.get::<_, i64>(3)? as usize,
        start_secs: row.get(4)?,
        end_secs: row.get(5)?,
        text: row.get(6)?,
        content_hash: row.get(7)?,
    })
}

fn map_summary_row(row: &rusqlite::Row<'_>) -> rusqlite::Result<Summary> {
    let kind_str: String = row.get(3)?;
    Ok(Summary {
        id: row.get(0)?,
        project_id: row.get(1)?,
        video_id: row.get(2)?,
        kind: SummaryKind::from_db(&kind_str),
        model: row.get(4)?,
        content: row.get(5)?,
        created_at: row.get(6)?,
    })
}

fn now_unix() -> i64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_secs() as i64)
        .unwrap_or(0)
}

fn slugify(input: &str) -> String {
    let mut out = String::new();
    let mut last_dash = false;
    for ch in input.trim().chars() {
        if ch.is_ascii_alphanumeric() {
            out.push(ch.to_ascii_lowercase());
            last_dash = false;
        } else if !last_dash && !out.is_empty() {
            out.push('-');
            last_dash = true;
        }
    }
    out.trim_end_matches('-').to_string()
}

/// Converts arbitrary user query text into a safe FTS5 query by quoting each alphanumeric term
/// and joining with OR for recall-friendly matching.
fn sanitize_fts_query(raw: &str) -> Option<String> {
    let terms: Vec<String> = raw
        .split(|c: char| !c.is_alphanumeric() && c != '_')
        .filter(|t| !t.is_empty())
        .map(|t| format!("\"{}\"", t.replace('"', "\"\"")))
        .collect();
    if terms.is_empty() {
        None
    } else {
        Some(terms.join(" OR "))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn sample_video(id: &str, title: &str) -> NewVideo {
        NewVideo {
            video_id: id.to_string(),
            title: title.to_string(),
            channel: Some("Test Channel".to_string()),
            duration_secs: Some(600),
            url: format!("https://www.youtube.com/watch?v={id}"),
        }
    }

    #[test]
    fn schema_and_project_crud_cascade() {
        let store = Store::open_in_memory().unwrap();
        let proj = store.create_project("Rust Research", Some("Notes")).unwrap();
        assert_eq!(proj.id, "rust-research");
        assert_eq!(store.list_projects().unwrap().len(), 1);

        store
            .save_video(&proj.id, &sample_video("vid1", "Ownership Basics"))
            .unwrap();
        let segs = vec![NewTranscriptSegment {
            start_secs: 0.0,
            duration_secs: 5.0,
            text: "Rust prevents data races at compile time.".to_string(),
        }];
        assert_eq!(
            store
                .save_transcript_segments(&proj.id, "vid1", &segs)
                .unwrap(),
            1
        );
        let chunks = store
            .save_chunks(
                &proj.id,
                "vid1",
                &[NewChunk {
                    chunk_index: 0,
                    start_secs: 0.0,
                    end_secs: 5.0,
                    text: "Rust prevents data races at compile time.".to_string(),
                }],
            )
            .unwrap();
        store
            .upsert_embedding(chunks[0].id, "embed-1", &chunks[0].content_hash, &[1.0, 0.0])
            .unwrap();
        store
            .save_summary(&proj.id, Some("vid1"), SummaryKind::Video, "m1", "Sum 1")
            .unwrap();
        store
            .append_chat_message(&proj.id, "user", "What about borrowing?")
            .unwrap();

        assert!(store.delete_project(&proj.id).unwrap());
        assert!(!store.delete_project(&proj.id).unwrap());
        assert!(store.list_projects().unwrap().is_empty());
        assert!(store.get_chunks_for_project(&proj.id).unwrap().is_empty());
        assert!(store.list_summaries(&proj.id).unwrap().is_empty());
        assert!(store.list_chat_messages(&proj.id).unwrap().is_empty());
    }

    #[test]
    fn fts5_search_and_sync_on_replace() {
        let store = Store::open_in_memory().unwrap();
        let p = store.create_project("AI", None).unwrap();
        store
            .save_video(&p.id, &sample_video("v1", "RAG Intro"))
            .unwrap();
        store
            .save_chunks(
                &p.id,
                "v1",
                &[
                    NewChunk {
                        chunk_index: 0,
                        start_secs: 10.0,
                        end_secs: 40.0,
                        text: "Reciprocal rank fusion combines vector search and BM25.".to_string(),
                    },
                    NewChunk {
                        chunk_index: 1,
                        start_secs: 40.0,
                        end_secs: 80.0,
                        text: "SQLite FTS5 provides fast embedded keyword search.".to_string(),
                    },
                ],
            )
            .unwrap();

        let hits = store
            .search_fts(&p.id, "fusion? bm25!", 5)
            .unwrap();
        assert_eq!(hits.len(), 1);
        assert_eq!(hits[0].chunk_index, 0);
        assert!(hits[0].score > 0.0);

        // Replace chunks and confirm old text is removed from FTS5 via DELETE trigger
        store
            .save_chunks(
                &p.id,
                "v1",
                &[NewChunk {
                    chunk_index: 0,
                    start_secs: 0.0,
                    end_secs: 30.0,
                    text: "Completely updated transcript about embeddings.".to_string(),
                }],
            )
            .unwrap();
        assert!(store.search_fts(&p.id, "fusion", 5).unwrap().is_empty());
        assert_eq!(store.search_fts(&p.id, "embeddings", 5).unwrap().len(), 1);
    }

    #[test]
    fn embedding_cache_dedupe_and_cosine_search() {
        let store = Store::open_in_memory().unwrap();
        let p = store.create_project("Vectors", None).unwrap();
        store
            .save_video(&p.id, &sample_video("v1", "V1"))
            .unwrap();
        let chunks = store
            .save_chunks(
                &p.id,
                "v1",
                &[
                    NewChunk {
                        chunk_index: 0,
                        start_secs: 0.0,
                        end_secs: 10.0,
                        text: "alpha text".to_string(),
                    },
                    NewChunk {
                        chunk_index: 1,
                        start_secs: 10.0,
                        end_secs: 20.0,
                        text: "beta text".to_string(),
                    },
                    NewChunk {
                        chunk_index: 2,
                        start_secs: 20.0,
                        end_secs: 30.0,
                        text: "alpha text".to_string(),
                    },
                ],
            )
            .unwrap();

        // Identical text produces identical SHA-256 content_hash
        assert_eq!(chunks[0].content_hash, chunks[2].content_hash);
        assert_ne!(chunks[0].content_hash, chunks[1].content_hash);

        let alpha_vec = [0.9_f32, 0.1_f32, 0.0_f32];
        let beta_vec = [0.0_f32, 0.1_f32, 0.9_f32];
        store
            .upsert_embedding(chunks[0].id, "test-embed", &chunks[0].content_hash, &alpha_vec)
            .unwrap();
        store
            .upsert_embedding(chunks[1].id, "test-embed", &chunks[1].content_hash, &beta_vec)
            .unwrap();

        // Cache hit for chunk 2 using chunk 0's SHA-256 digest
        let cached = store
            .lookup_embedding_by_hash("test-embed", &chunks[2].content_hash)
            .unwrap()
            .expect("expected cache hit");
        assert_eq!(cached, alpha_vec.to_vec());
        assert!(store
            .lookup_embedding_by_hash("other-model", &chunks[2].content_hash)
            .unwrap()
            .is_none());

        let hits = store
            .search_embeddings(&p.id, "test-embed", &[1.0, 0.0, 0.0], 2)
            .unwrap();
        assert_eq!(hits.len(), 2);
        assert_eq!(hits[0].chunk_id, chunks[0].id);
        assert!(hits[0].score > hits[1].score);
    }

    #[test]
    fn cosine_similarity_edge_cases() {
        assert!((cosine_similarity(&[1.0, 0.0], &[1.0, 0.0]) - 1.0).abs() < 1e-6);
        assert!(cosine_similarity(&[1.0, 0.0], &[0.0, 1.0]).abs() < 1e-6);
        assert_eq!(cosine_similarity(&[], &[]), 0.0);
        assert_eq!(cosine_similarity(&[0.0, 0.0], &[1.0, 0.0]), 0.0);
        assert_eq!(cosine_similarity(&[1.0], &[1.0, 2.0]), 0.0);
    }

    #[test]
    fn summaries_and_chat_memory_clear() {
        let store = Store::open_in_memory().unwrap();
        let p = store.create_project("Notes", None).unwrap();
        store.save_video(&p.id, &sample_video("v1", "V1")).unwrap();
        store
            .save_summary(&p.id, Some("v1"), SummaryKind::Video, "m1", "First")
            .unwrap();
        store
            .save_summary(&p.id, Some("v1"), SummaryKind::Video, "m2", "Latest")
            .unwrap();
        store
            .save_summary(&p.id, None, SummaryKind::Consolidated, "m2", "Cross-video")
            .unwrap();

        assert_eq!(
            store.get_video_summary(&p.id, "v1").unwrap().unwrap().content,
            "Latest"
        );
        assert_eq!(
            store.get_project_summary(&p.id).unwrap().unwrap().content,
            "Cross-video"
        );

        store.append_chat_message(&p.id, "user", "Hi").unwrap();
        store
            .append_chat_message(&p.id, "assistant", "Hello")
            .unwrap();
        assert_eq!(store.list_chat_messages(&p.id).unwrap().len(), 2);
        assert_eq!(store.clear_chat_history(&p.id).unwrap(), 2);
        assert!(store.list_chat_messages(&p.id).unwrap().is_empty());
    }

    #[test]
    fn clear_session_messages_only_clears_target_and_resets_agent_state() {
        let store = Store::open_in_memory().unwrap();
        let p = store.create_project("Chats", None).unwrap();
        let s1 = store.create_chat_session(&p.id, "First").unwrap();
        let s2 = store.create_chat_session(&p.id, "Second").unwrap();
        store.append_session_message(&p.id, &s1.id, "user", "Q1").unwrap();
        store.append_session_message(&p.id, &s2.id, "user", "Q2").unwrap();
        store
            .set_chat_session_agent_state(&s1.id, Some("agy"), Some("conv-1"), Some("hash-1"))
            .unwrap();
        store
            .set_chat_session_agent_state(&s2.id, Some("agy"), Some("conv-2"), Some("hash-2"))
            .unwrap();

        assert_eq!(store.clear_session_messages(&s1.id).unwrap(), 1);
        assert!(store.list_session_messages(&s1.id).unwrap().is_empty());
        assert_eq!(
            store.get_chat_session_agent_state(&s1.id).unwrap(),
            Some((None, None, None))
        );
        // Sibling session remains completely untouched
        assert_eq!(store.list_session_messages(&s2.id).unwrap().len(), 1);
        assert_eq!(
            store.get_chat_session_agent_state(&s2.id).unwrap(),
            Some((
                Some("agy".to_string()),
                Some("conv-2".to_string()),
                Some("hash-2".to_string())
            ))
        );
    }
}
