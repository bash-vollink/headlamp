//! Clipboard history storage: one SQLite file (mode 0600) in the app data dir.
//! Content never goes to the log.

use super::capture::{Captured, Kind};
use parking_lot::Mutex;
use rusqlite::{Connection, OptionalExtension, params};
use std::path::Path;

/// List metadata for one entry (no blobs).
#[derive(Debug, Clone)]
pub struct Entry {
    pub id: i64,
    pub kind: Kind,
    pub plain: String,
    pub files: Vec<String>,
    pub source_name: Option<String>,
    pub created: i64,
    pub last_used: i64,
    pub pinned: bool,
    pub width: Option<u32>,
    pub height: Option<u32>,
    pub size: i64,
    pub has_rich: bool,
}

/// Everything needed to put an entry back on the pasteboard.
pub struct Full {
    pub entry: Entry,
    pub rich: Option<(String, Vec<u8>)>,
    pub png: Option<Vec<u8>>,
}

pub struct Store {
    conn: Mutex<Connection>,
}

const COLS: &str = "id, kind, plain, files, source_name, created, last_used, pinned, width, height, size, rich_type IS NOT NULL";

impl Store {
    pub fn open(path: &Path) -> rusqlite::Result<Self> {
        if let Some(dir) = path.parent() {
            let _ = std::fs::create_dir_all(dir);
        }
        // Create the file 0600 first; SQLite gives its journal files the same mode.
        {
            use std::os::unix::fs::{OpenOptionsExt, PermissionsExt};
            let _ = std::fs::OpenOptions::new()
                .create(true)
                .append(true)
                .mode(0o600)
                .open(path);
            let _ = std::fs::set_permissions(path, std::fs::Permissions::from_mode(0o600));
        }
        Self::init(Connection::open(path)?)
    }

    #[cfg(test)]
    pub fn open_in_memory() -> rusqlite::Result<Self> {
        Self::init(Connection::open_in_memory()?)
    }

    fn init(conn: Connection) -> rusqlite::Result<Self> {
        conn.execute_batch(
            "PRAGMA journal_mode = WAL;
             PRAGMA synchronous = NORMAL;
             CREATE TABLE IF NOT EXISTS entries (
               id INTEGER PRIMARY KEY,
               hash TEXT NOT NULL UNIQUE,
               kind TEXT NOT NULL,
               plain TEXT NOT NULL,
               files TEXT NOT NULL DEFAULT '[]',
               rich_type TEXT,
               rich BLOB,
               image BLOB,
               thumb BLOB,
               width INTEGER,
               height INTEGER,
               size INTEGER NOT NULL DEFAULT 0,
               source_name TEXT,
               source_bundle TEXT,
               created INTEGER NOT NULL,
               last_used INTEGER NOT NULL,
               pinned INTEGER NOT NULL DEFAULT 0
             );
             CREATE INDEX IF NOT EXISTS entries_order ON entries (pinned DESC, last_used DESC);
             CREATE TABLE IF NOT EXISTS meta (key TEXT PRIMARY KEY, value TEXT NOT NULL);",
        )?;
        Ok(Self {
            conn: Mutex::new(conn),
        })
    }

    /// Insert a new entry, or move an identical existing one to the top.
    /// Returns (id, inserted).
    pub fn add(
        &self,
        c: &Captured,
        source_name: Option<&str>,
        source_bundle: Option<&str>,
        now: i64,
    ) -> rusqlite::Result<(i64, bool)> {
        let conn = self.conn.lock();
        let hash = c.hash();
        if let Some(id) = conn
            .query_row("SELECT id FROM entries WHERE hash = ?1", [&hash], |r| {
                r.get(0)
            })
            .optional()?
        {
            conn.execute(
                "UPDATE entries SET last_used = ?1 WHERE id = ?2",
                params![now, id],
            )?;
            return Ok((id, false));
        }
        let (rich_type, rich) = match &c.rich {
            Some((t, d)) => (Some(t.as_str()), Some(d.as_slice())),
            None => (None, None),
        };
        let img = c.image.as_ref();
        conn.execute(
            "INSERT INTO entries (hash, kind, plain, files, rich_type, rich, image, thumb, width, height,
                                  size, source_name, source_bundle, created, last_used)
             VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11, ?12, ?13, ?14, ?14)",
            params![
                hash,
                c.kind.as_str(),
                c.plain,
                serde_json::to_string(&c.files).unwrap_or_else(|_| "[]".into()),
                rich_type,
                rich,
                img.map(|i| i.png.as_slice()),
                img.map(|i| i.thumb.as_slice()),
                img.map(|i| i.width),
                img.map(|i| i.height),
                c.size() as i64,
                source_name,
                source_bundle,
                now,
            ],
        )?;
        Ok((conn.last_insert_rowid(), true))
    }

    /// Entries matching every whitespace-separated term (in the text, file
    /// paths or source app), pinned first, then most recently used.
    pub fn search(&self, query: &str, limit: usize) -> Vec<Entry> {
        let terms: Vec<String> = query
            .split_whitespace()
            .map(|t| {
                let esc = t
                    .replace('\\', "\\\\")
                    .replace('%', "\\%")
                    .replace('_', "\\_");
                format!("%{esc}%")
            })
            .collect();
        let mut sql = format!("SELECT {COLS} FROM entries");
        for (i, _) in terms.iter().enumerate() {
            sql.push_str(if i == 0 { " WHERE " } else { " AND " });
            sql.push_str(&format!(
                "(plain LIKE ?{n} ESCAPE '\\' OR IFNULL(source_name, '') LIKE ?{n} ESCAPE '\\')",
                n = i + 1
            ));
        }
        sql.push_str(&format!(
            " ORDER BY pinned DESC, last_used DESC, id DESC LIMIT {limit}"
        ));
        let conn = self.conn.lock();
        let Ok(mut stmt) = conn.prepare(&sql) else {
            return Vec::new();
        };
        stmt.query_map(rusqlite::params_from_iter(terms.iter()), row_to_entry)
            .map(|rows| rows.flatten().collect())
            .unwrap_or_default()
    }

    pub fn get(&self, id: i64) -> Option<Full> {
        let conn = self.conn.lock();
        conn.query_row(
            &format!("SELECT {COLS}, rich_type, rich, image FROM entries WHERE id = ?1"),
            [id],
            |r| {
                let entry = row_to_entry(r)?;
                let rich_type: Option<String> = r.get(12)?;
                let rich: Option<Vec<u8>> = r.get(13)?;
                Ok(Full {
                    entry,
                    rich: rich_type.zip(rich),
                    png: r.get(14)?,
                })
            },
        )
        .optional()
        .ok()
        .flatten()
    }

    /// PNG bytes of the thumbnail (`thumb = true`) or the full image.
    pub fn image(&self, id: i64, thumb: bool) -> Option<Vec<u8>> {
        let col = if thumb { "thumb" } else { "image" };
        self.conn
            .lock()
            .query_row(
                &format!("SELECT {col} FROM entries WHERE id = ?1"),
                [id],
                |r| r.get(0),
            )
            .optional()
            .ok()
            .flatten()
            .flatten()
    }

    pub fn touch(&self, id: i64, now: i64) {
        let _ = self.conn.lock().execute(
            "UPDATE entries SET last_used = ?1 WHERE id = ?2",
            params![now, id],
        );
    }

    pub fn set_pinned(&self, id: i64, pinned: bool) -> bool {
        self.conn
            .lock()
            .execute(
                "UPDATE entries SET pinned = ?1 WHERE id = ?2",
                params![pinned, id],
            )
            .is_ok_and(|n| n > 0)
    }

    pub fn delete(&self, id: i64) -> bool {
        self.conn
            .lock()
            .execute("DELETE FROM entries WHERE id = ?1", [id])
            .is_ok_and(|n| n > 0)
    }

    /// Delete everything that isn't pinned. Returns how many were deleted.
    pub fn clear_unpinned(&self) -> usize {
        let conn = self.conn.lock();
        let n = conn
            .execute("DELETE FROM entries WHERE pinned = 0", [])
            .unwrap_or(0);
        let _ = conn.execute_batch("PRAGMA wal_checkpoint(TRUNCATE); VACUUM;");
        n
    }

    /// Apply retention: drop unpinned entries older than `max_age_days`, then
    /// keep only the `max_entries` most recently used unpinned ones.
    pub fn prune(&self, now: i64, max_age_days: u32, max_entries: u32) -> usize {
        let conn = self.conn.lock();
        let cutoff = now - max_age_days as i64 * 86_400;
        let mut n = conn
            .execute(
                "DELETE FROM entries WHERE pinned = 0 AND last_used < ?1",
                [cutoff],
            )
            .unwrap_or(0);
        n += conn
            .execute(
                "DELETE FROM entries WHERE pinned = 0 AND id NOT IN
                   (SELECT id FROM entries WHERE pinned = 0 ORDER BY last_used DESC, id DESC LIMIT ?1)",
                [max_entries],
            )
            .unwrap_or(0);
        n
    }

    pub fn count(&self) -> usize {
        self.conn
            .lock()
            .query_row("SELECT COUNT(*) FROM entries", [], |r| r.get::<_, i64>(0))
            .unwrap_or(0) as usize
    }

    pub fn meta(&self, key: &str) -> Option<String> {
        self.conn
            .lock()
            .query_row("SELECT value FROM meta WHERE key = ?1", [key], |r| r.get(0))
            .optional()
            .ok()
            .flatten()
    }

    pub fn set_meta(&self, key: &str, value: &str) {
        let _ = self.conn.lock().execute(
            "INSERT INTO meta (key, value) VALUES (?1, ?2)
             ON CONFLICT(key) DO UPDATE SET value = excluded.value",
            params![key, value],
        );
    }
}

fn row_to_entry(r: &rusqlite::Row) -> rusqlite::Result<Entry> {
    let files: String = r.get(3)?;
    Ok(Entry {
        id: r.get(0)?,
        kind: Kind::parse(&r.get::<_, String>(1)?),
        plain: r.get(2)?,
        files: serde_json::from_str(&files).unwrap_or_default(),
        source_name: r.get(4)?,
        created: r.get(5)?,
        last_used: r.get(6)?,
        pinned: r.get(7)?,
        width: r.get(8)?,
        height: r.get(9)?,
        size: r.get(10)?,
        has_rich: r.get(11)?,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn add(s: &Store, text: &str, at: i64) -> i64 {
        s.add(
            &Captured::text(text),
            Some("Notes"),
            Some("com.apple.Notes"),
            at,
        )
        .unwrap()
        .0
    }

    #[test]
    fn duplicates_move_to_the_top() {
        let s = Store::open_in_memory().unwrap();
        let a = add(&s, "alpha", 1);
        add(&s, "beta", 2);
        let (again, inserted) = s.add(&Captured::text("alpha"), None, None, 3).unwrap();
        assert_eq!((again, inserted), (a, false));
        let order: Vec<_> = s.search("", 10).into_iter().map(|e| e.plain).collect();
        assert_eq!(order, ["alpha", "beta"]);
        assert_eq!(s.count(), 2);
    }

    #[test]
    fn search_matches_all_terms_case_insensitively() {
        let s = Store::open_in_memory().unwrap();
        add(&s, "The Quick brown fox", 1);
        add(&s, "quick silver", 2);
        add(&s, "100% sure_thing", 3);
        let hits = |q: &str| {
            s.search(q, 10)
                .into_iter()
                .map(|e| e.plain)
                .collect::<Vec<_>>()
        };
        assert_eq!(hits("quick"), ["quick silver", "The Quick brown fox"]);
        assert_eq!(hits("QUICK fox"), ["The Quick brown fox"]);
        assert_eq!(hits("notes"), hits(""), "source app is searchable");
        // LIKE wildcards in the query are literal.
        assert_eq!(hits("%"), ["100% sure_thing"]);
        assert_eq!(hits("e_t"), ["100% sure_thing"]);
        assert!(hits("x_y").is_empty());
    }

    #[test]
    fn pinned_entries_come_first_and_survive_retention() {
        let s = Store::open_in_memory().unwrap();
        let old = add(&s, "old pinned", 1);
        s.set_pinned(old, true);
        for i in 0..10 {
            add(&s, &format!("entry {i}"), 1_000 + i);
        }
        let now = 1_000 + 40 * 86_400;
        add(&s, "fresh", now);
        assert_eq!(s.search("", 1)[0].plain, "old pinned");
        // 30 days: everything unpinned except "fresh" is too old.
        assert_eq!(s.prune(now, 30, 1000), 10);
        let left: Vec<_> = s.search("", 50).into_iter().map(|e| e.plain).collect();
        assert_eq!(left, ["old pinned", "fresh"]);
    }

    #[test]
    fn retention_caps_unpinned_count() {
        let s = Store::open_in_memory().unwrap();
        for i in 0..20 {
            add(&s, &format!("e{i}"), 100 + i);
        }
        let p = add(&s, "keep me", 1);
        s.set_pinned(p, true);
        assert_eq!(s.prune(200, 30, 5), 15);
        let left: Vec<_> = s.search("", 50).into_iter().map(|e| e.plain).collect();
        assert_eq!(left, ["keep me", "e19", "e18", "e17", "e16", "e15"]);
        assert_eq!(s.clear_unpinned(), 5);
        assert_eq!(s.count(), 1);
    }

    #[test]
    fn file_is_private() {
        use std::os::unix::fs::PermissionsExt;
        let dir = std::env::temp_dir().join(format!("headlamp-clip-test-{}", std::process::id()));
        let path = dir.join("clipboard.sqlite");
        let s = Store::open(&path).unwrap();
        add(&s, "x", 1);
        let mode = std::fs::metadata(&path).unwrap().permissions().mode() & 0o777;
        assert_eq!(mode, 0o600);
        drop(s);
        let _ = std::fs::remove_dir_all(dir);
    }
}
