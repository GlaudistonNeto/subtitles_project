use rusqlite::{Connection, OptionalExtension};
use std::sync::{Arc, Mutex};
use std::path::PathBuf;
use std::fs;

#[derive(Clone)]
pub struct DbManager {
    pub conn: Arc<Mutex<Connection>>,
}

impl DbManager {
    pub fn new(path: PathBuf) -> Self {
        if let Some(parent) = path.parent() {
            let _ = fs::create_dir_all(parent);
        }
        let conn = Connection::open(path).expect("Failed to open database");
        Self::from_connection(conn)
    }

    #[cfg(test)]
    pub fn in_memory() -> Self {
        Self::from_connection(Connection::open_in_memory().expect("Failed to open in-memory database"))
    }

    fn from_connection(conn: Connection) -> Self {
        conn.execute_batch(
            "CREATE TABLE IF NOT EXISTS jobs (
                id TEXT PRIMARY KEY,
                file_path TEXT NOT NULL,
                status TEXT NOT NULL,
                created_at DATETIME DEFAULT CURRENT_TIMESTAMP
            );
            CREATE TABLE IF NOT EXISTS results (
                job_id TEXT PRIMARY KEY,
                content TEXT,
                FOREIGN KEY(job_id) REFERENCES jobs(id)
            );",
        )
        .expect("Failed to initialize schema");
        DbManager {
            conn: Arc::new(Mutex::new(conn)),
        }
    }

    fn lock(&self) -> std::sync::MutexGuard<'_, Connection> {
        self.conn.lock().unwrap_or_else(|e| e.into_inner())
    }

    pub fn add_job(&self, id: &str, file_path: &str) -> rusqlite::Result<()> {
        self.lock().execute(
            "INSERT INTO jobs (id, file_path, status) VALUES (?1, ?2, 'pending')",
            [id, file_path],
        )?;
        Ok(())
    }

    pub fn update_job_status(&self, id: &str, status: &str) -> rusqlite::Result<usize> {
        self.lock()
            .execute("UPDATE jobs SET status = ?1 WHERE id = ?2", [status, id])
    }

    pub fn get_job_status(&self, id: &str) -> rusqlite::Result<Option<String>> {
        self.lock()
            .query_row("SELECT status FROM jobs WHERE id = ?1", [id], |r| r.get(0))
            .optional()
    }
}
