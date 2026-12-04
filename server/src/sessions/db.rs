//! 只读打开其它应用的 SQLite：有 WAL 时在临时目录复制数据库再读，
//! 避免在对方目录旁创建或修改 -wal / -shm。

use std::path::{Path, PathBuf};

use sqlx::sqlite::{SqliteConnectOptions, SqliteConnection};
use sqlx::Connection;

pub struct Snapshot {
    pub conn: SqliteConnection,
    _temp: Option<TempDir>,
}

/// 临时目录的所有者：无论 `close` 还是提前返回，都会删除自己的目录。
struct TempDir(PathBuf);

impl Drop for TempDir {
    fn drop(&mut self) {
        std::fs::remove_dir_all(&self.0).ok();
    }
}

impl Snapshot {
    pub async fn open(path: &Path) -> Option<Self> {
        if !path.is_file() {
            return None;
        }
        let wal = PathBuf::from(format!("{}-wal", path.display()));
        let wal_present = std::fs::metadata(&wal)
            .map(|meta| meta.len() > 0)
            .unwrap_or(false);
        if !wal_present {
            let options = SqliteConnectOptions::new()
                .filename(path)
                .read_only(true)
                .immutable(true);
            return Some(Self {
                conn: SqliteConnection::connect_with(&options).await.ok()?,
                _temp: None,
            });
        }
        let temp = TempDir(std::env::temp_dir().join(format!(
            "cursor-byok-sessions-{}",
            uuid::Uuid::new_v4().simple()
        )));
        std::fs::create_dir_all(&temp.0).ok()?;
        let copy = temp.0.join("snapshot.db");
        if std::fs::copy(path, &copy).is_err() {
            return None;
        }
        for suffix in ["-wal", "-shm"] {
            let side = PathBuf::from(format!("{}{suffix}", path.display()));
            if side.is_file() {
                std::fs::copy(&side, temp.0.join(format!("snapshot.db{suffix}"))).ok();
            }
        }
        let options = SqliteConnectOptions::new().filename(&copy);
        let conn = SqliteConnection::connect_with(&options).await.ok()?;
        Some(Self {
            conn,
            _temp: Some(temp),
        })
    }

    pub async fn close(self) {
        let _ = self.conn.close().await;
        // 剩余的 temp 守卫在函数结束时删除临时目录。
    }
}
