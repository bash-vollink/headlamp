//! Saved AI conversations (SQLite, mode 0600, in the app data dir).

use super::client::Message;
use parking_lot::Mutex;
use rusqlite::{Connection, OptionalExtension, params};
use std::path::Path;

#[derive(Debug, Clone)]
pub struct Conversation {
    pub id: i64,
    pub title: String,
    pub profile_id: String,
    pub model: String,
    pub updated: i64,
    pub messages: Vec<Message>,
}

pub struct Store {
    conn: Mutex<Connection>,
}

impl Store {
    pub fn open(path: &Path) -> rusqlite::Result<Self> {
        if let Some(dir) = path.parent() {
            let _ = std::fs::create_dir_all(dir);
        }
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
             PRAGMA foreign_keys = ON;
             CREATE TABLE IF NOT EXISTS conversations (
               id INTEGER PRIMARY KEY,
               title TEXT NOT NULL,
               profile_id TEXT NOT NULL,
               model TEXT NOT NULL,
               created INTEGER NOT NULL,
               updated INTEGER NOT NULL
             );
             CREATE TABLE IF NOT EXISTS messages (
               id INTEGER PRIMARY KEY,
               conversation_id INTEGER NOT NULL REFERENCES conversations(id) ON DELETE CASCADE,
               role TEXT NOT NULL,
               content TEXT NOT NULL
             );",
        )?;
        Ok(Self {
            conn: Mutex::new(conn),
        })
    }

    /// Create or update a conversation with all its messages. Returns its id.
    pub fn save(
        &self,
        id: Option<i64>,
        title: &str,
        profile_id: &str,
        model: &str,
        messages: &[Message],
        now: i64,
    ) -> rusqlite::Result<i64> {
        let mut conn = self.conn.lock();
        let tx = conn.transaction()?;
        let id = match id {
            Some(id) => {
                tx.execute(
                    "UPDATE conversations SET title = ?1, profile_id = ?2, model = ?3, updated = ?4 WHERE id = ?5",
                    params![title, profile_id, model, now, id],
                )?;
                tx.execute("DELETE FROM messages WHERE conversation_id = ?1", [id])?;
                id
            }
            None => {
                tx.execute(
                    "INSERT INTO conversations (title, profile_id, model, created, updated) VALUES (?1, ?2, ?3, ?4, ?4)",
                    params![title, profile_id, model, now],
                )?;
                tx.last_insert_rowid()
            }
        };
        for m in messages {
            tx.execute(
                "INSERT INTO messages (conversation_id, role, content) VALUES (?1, ?2, ?3)",
                params![id, m.role, m.content],
            )?;
        }
        tx.commit()?;
        Ok(id)
    }

    /// Conversations, newest first (messages not loaded).
    pub fn list(&self, limit: usize) -> Vec<Conversation> {
        let conn = self.conn.lock();
        let Ok(mut stmt) = conn.prepare(&format!(
            "SELECT id, title, profile_id, model, updated FROM conversations ORDER BY updated DESC, id DESC LIMIT {limit}"
        )) else {
            return Vec::new();
        };
        stmt.query_map([], |r| {
            Ok(Conversation {
                id: r.get(0)?,
                title: r.get(1)?,
                profile_id: r.get(2)?,
                model: r.get(3)?,
                updated: r.get(4)?,
                messages: Vec::new(),
            })
        })
        .map(|rows| rows.flatten().collect())
        .unwrap_or_default()
    }

    pub fn get(&self, id: i64) -> Option<Conversation> {
        let conn = self.conn.lock();
        let mut c = conn
            .query_row(
                "SELECT id, title, profile_id, model, updated FROM conversations WHERE id = ?1",
                [id],
                |r| {
                    Ok(Conversation {
                        id: r.get(0)?,
                        title: r.get(1)?,
                        profile_id: r.get(2)?,
                        model: r.get(3)?,
                        updated: r.get(4)?,
                        messages: Vec::new(),
                    })
                },
            )
            .optional()
            .ok()??;
        let mut stmt = conn
            .prepare("SELECT role, content FROM messages WHERE conversation_id = ?1 ORDER BY id")
            .ok()?;
        c.messages = stmt
            .query_map([id], |r| {
                Ok(Message {
                    role: r.get(0)?,
                    content: r.get(1)?,
                })
            })
            .ok()?
            .flatten()
            .collect();
        Some(c)
    }

    pub fn delete(&self, id: i64) -> bool {
        self.conn
            .lock()
            .execute("DELETE FROM conversations WHERE id = ?1", [id])
            .is_ok_and(|n| n > 0)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn m(role: &str, c: &str) -> Message {
        Message {
            role: role.into(),
            content: c.into(),
        }
    }

    #[test]
    fn save_update_list_delete() {
        let s = Store::open_in_memory().unwrap();
        let a = s
            .save(None, "first", "p", "m1", &[m("user", "hi")], 1)
            .unwrap();
        let b = s
            .save(None, "second", "p", "m1", &[m("user", "yo")], 2)
            .unwrap();
        s.save(
            Some(a),
            "first",
            "p",
            "m2",
            &[m("user", "hi"), m("assistant", "hello")],
            3,
        )
        .unwrap();
        let list = s.list(10);
        assert_eq!(list.iter().map(|c| c.id).collect::<Vec<_>>(), [a, b]);
        let c = s.get(a).unwrap();
        assert_eq!(c.model, "m2");
        assert_eq!(c.messages, [m("user", "hi"), m("assistant", "hello")]);
        assert!(s.delete(a));
        assert!(s.get(a).is_none());
        assert_eq!(s.list(10).len(), 1);
    }
}
