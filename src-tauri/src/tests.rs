#[cfg(test)]
mod tests {
    use super::*;
    use crate::db::DbManager;
    use std::sync::Arc;
    use std::sync::Mutex;
    use std::path::PathBuf;

    #[test]
    fn test_db_initialization() {
        let db_path = PathBuf::from("test_subtitles.db");
        // Cleanup from previous runs
        if db_path.exists() {
            std::fs::remove_file(&db_path).ok();
        }

        let manager = DbManager::new(db_path.clone());
        assert!(db_path.exists());

        // Cleanup
        if db_path.exists() {
            std::fs::remove_file(&db_path).ok();
        }
    }

    #[test]
    fn test_add_and_update_job() {
        let db_path = PathBuf::from("test_jobs.db");
        if db_path.exists() {
            std::fs::remove_file(&db_path).ok();
        }

        let manager = DbManager::new(db_path.clone());
        let job_id = "test_job_123";
        let file_path = "test_file.mp4";

        manager.add_job(job_id, file_path).unwrap();

        // Verify the status is 'pending'
        let conn = manager.conn.lock().unwrap();
        let mut stmt = conn.prepare("SELECT status FROM jobs WHERE id = ?").unwrap();
        let status: String = stmt.query_row([job_id], |row| row.get(0)).unwrap();
        assert_eq!(status, "pending");

        // Update status
        manager.update_job_status(job_id, "processing").unwrap();

        let conn = manager.conn.lock().unwrap();
        let mut stmt = conn.prepare("SELECT status FROM jobs WHERE id = ?").unwrap();
        let status: String = stmt.query_row([job_id], |row| row.get(0)).unwrap();
        assert_eq!(status, "processing");

        // Cleanup
        if db_path.exists() {
            std::fs::remove_file(&db_path).ok();
        }
    }
}
