#[cfg(test)]
mod tests {
    use super::*;
    use crate::db::DbManager;

    #[test]
    fn test_db_initialization() {
        let _ = DbManager::in_memory();
        assert!(true);
    }

    #[test]
    fn test_add_and_update_job() {
        let manager = DbManager::in_memory();
        let job_id = "test_job_123";
        let file_path = "test_file.mp4";

        manager.add_job(job_id, file_path).unwrap();

        // Verify the status is 'pending'
        {
            let conn = manager.conn.lock().unwrap();
            let mut stmt = conn.prepare("SELECT status FROM jobs WHERE id = ?").unwrap();
            let status: String = stmt.query_row([job_id], |row| row.get(0)).unwrap();
            assert_eq!(status, "pending");
        }

        // Update status
        manager.update_job_status(job_id, "processing").unwrap();

        {
            let conn = manager.conn.lock().unwrap();
            let mut stmt = conn.prepare("SELECT status FROM jobs WHERE id = ?").unwrap();
            let status: String = stmt.query_row([job_id], |row| row.get(0)).unwrap();
            assert_eq!(status, "processing");
        }
    }
}
