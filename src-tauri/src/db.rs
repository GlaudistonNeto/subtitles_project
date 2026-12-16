use rusqlite::Connection;
use std::sync::{Arc, Mutex};
use std::path::PathBuf;
use std::fs;

#[derive(Clone)]
pub struct DbManager {
    pub conn: Arc<Mutex<Connection>>,
}

impl DbManager {
    pub fn new(path: PathBuf) -> Self {
        if !path.exists() {
            let _ = fs::create_dir_all(path.parent().unwrap());
            let _ = fs::File::create(&path);
        }
        
        let conn = Connection::open(path).expect("Failed to open database");
        
        // Initialize tables
        let mut conn = conn;
        conn.execute(
            "CREATE TABLE IF NOT EXISTS jobs (
                id TEXT PRIMARY KEY,
                file_path TEXT NOT NULL,
                status TEXT NOT NULL,
                created_at DATETIME DEFAULT CURRENT_TIMESTAMP
            )",
            [],
        ).expect("Failed to create jobs table");

        conn.execute(
            "CREATE TABLE IF NOT EXISTS results (
                job_id TEXT PRIMARY KEY,
                content TEXT,
                FOREIGN KEY(job_id) REFERENCES jobs(id)
            )",
            [],
        ).expect("Failed to create results table");

        DbManager {
            conn: Arc::new(Mutex::new(conn)),
        }
    }

    pub fn add_job(&self, id: &str, file_path: &str) -> rusqlite::Result<()> {
        let conn = self.conn.lock().unwrap();
        conn.execute(
            "INSERT INTO jobs (id, file_path, status) VALUES (?, ?, 'pending')",
            [id, file_path],
        )?;
        Ok(())
    }

    pub fn update_job_status(&self, id: &str, status: &str) -> rusqlite::Result<()> {
        let conn = self.conn.lock().unwrap();
        conn.execute(
            "UPDATE jobs SET status = ? WHERE id = ?",
            [status, id],
        )?;
        Ok(())
    }
}
