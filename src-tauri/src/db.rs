use rusqlite::{Connection, OptionalExtension};
use serde::Serialize;
use std::fs;
use std::path::PathBuf;
use std::sync::{Arc, Mutex};

#[derive(Clone)]
pub struct DbManager {
    pub conn: Arc<Mutex<Connection>>,
}

/// O que o frontend precisa saber sobre um job.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct JobDetails {
    pub status: String,
    pub output_path: Option<String>,
    pub error_message: Option<String>,
}

/// Adiciona uma coluna a um banco criado antes dela existir.
/// `table`, `column` e `definition` vêm sempre de constantes do código.
fn ensure_column(
    conn: &Connection,
    table: &str,
    column: &str,
    definition: &str,
) -> rusqlite::Result<()> {
    let exists = {
        let mut statement = conn.prepare(&format!("PRAGMA table_info({table})"))?;
        let names = statement.query_map([], |row| row.get::<_, String>(1))?;
        let mut found = false;
        for name in names {
            if name? == column {
                found = true;
            }
        }
        found
    };
    if !exists {
        conn.execute(
            &format!("ALTER TABLE {table} ADD COLUMN {column} {definition}"),
            [],
        )?;
    }
    Ok(())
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
                output_path TEXT,
                error_message TEXT,
                created_at DATETIME DEFAULT CURRENT_TIMESTAMP
            );
            CREATE TABLE IF NOT EXISTS results (
                job_id TEXT PRIMARY KEY,
                content TEXT,
                FOREIGN KEY(job_id) REFERENCES jobs(id)
            );",
        )
        .expect("Failed to initialize schema");
        // Bancos criados antes dessas colunas existirem.
        ensure_column(&conn, "jobs", "output_path", "TEXT").expect("Failed to migrate schema");
        ensure_column(&conn, "jobs", "error_message", "TEXT").expect("Failed to migrate schema");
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

    /// Marca o job como concluído e guarda onde o `.srt` foi gravado.
    pub fn complete_job(&self, id: &str, output_path: &str) -> rusqlite::Result<usize> {
        self.lock().execute(
            "UPDATE jobs SET status = 'completed', output_path = ?1, error_message = NULL WHERE id = ?2",
            [output_path, id],
        )
    }

    /// Marca o job como falho e guarda o motivo para a interface mostrar.
    pub fn fail_job(&self, id: &str, message: &str) -> rusqlite::Result<usize> {
        self.lock().execute(
            "UPDATE jobs SET status = 'failed', error_message = ?1 WHERE id = ?2",
            [message, id],
        )
    }

    pub fn get_job_status(&self, id: &str) -> rusqlite::Result<Option<String>> {
        self.lock()
            .query_row("SELECT status FROM jobs WHERE id = ?1", [id], |r| r.get(0))
            .optional()
    }

    pub fn get_job_details(&self, id: &str) -> rusqlite::Result<Option<JobDetails>> {
        self.lock()
            .query_row(
                "SELECT status, output_path, error_message FROM jobs WHERE id = ?1",
                [id],
                |row| {
                    Ok(JobDetails {
                        status: row.get(0)?,
                        output_path: row.get(1)?,
                        error_message: row.get(2)?,
                    })
                },
            )
            .optional()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_new_job_starts_pending_without_output_or_error() {
        let db = DbManager::in_memory();
        db.add_job("job", "/tmp/a.mp3").unwrap();
        let details = db.get_job_details("job").unwrap().unwrap();
        assert_eq!(details.status, "pending");
        assert_eq!(details.output_path, None);
        assert_eq!(details.error_message, None);
    }

    #[test]
    fn completing_a_job_stores_the_output_path() {
        let db = DbManager::in_memory();
        db.add_job("job", "/tmp/a.mp3").unwrap();
        db.complete_job("job", "/tmp/a.en.srt").unwrap();
        let details = db.get_job_details("job").unwrap().unwrap();
        assert_eq!(details.status, "completed");
        assert_eq!(details.output_path.as_deref(), Some("/tmp/a.en.srt"));
        assert_eq!(details.error_message, None);
    }

    #[test]
    fn failing_a_job_stores_the_reason() {
        let db = DbManager::in_memory();
        db.add_job("job", "/tmp/a.mp3").unwrap();
        db.fail_job("job", "No speech was detected in the file").unwrap();
        let details = db.get_job_details("job").unwrap().unwrap();
        assert_eq!(details.status, "failed");
        assert_eq!(
            details.error_message.as_deref(),
            Some("No speech was detected in the file")
        );
        assert_eq!(db.get_job_status("job").unwrap().as_deref(), Some("failed"));
    }

    #[test]
    fn an_unknown_job_has_no_details() {
        let db = DbManager::in_memory();
        assert_eq!(db.get_job_details("missing").unwrap(), None);
        assert_eq!(db.get_job_status("missing").unwrap(), None);
    }

    #[test]
    fn migrates_a_database_created_before_the_new_columns() {
        let conn = Connection::open_in_memory().unwrap();
        conn.execute_batch(
            "CREATE TABLE jobs (
                id TEXT PRIMARY KEY,
                file_path TEXT NOT NULL,
                status TEXT NOT NULL,
                created_at DATETIME DEFAULT CURRENT_TIMESTAMP
            );",
        )
        .unwrap();
        let db = DbManager::from_connection(conn);
        db.add_job("job", "/tmp/a.mp3").unwrap();
        db.complete_job("job", "/tmp/a.en.srt").unwrap();
        let details = db.get_job_details("job").unwrap().unwrap();
        assert_eq!(details.output_path.as_deref(), Some("/tmp/a.en.srt"));
    }
}
