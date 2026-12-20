//! CLI と GUI が同時にマウスへ話しかけないためのプロセス間ロック。
//! 応答は全プロセスに配信されるため、混ざるとプロファイルを取り違える恐れがある。

use crate::{Error, Result};
use std::fs::{File, TryLockError};
use std::time::{Duration, Instant};

/// 破棄されるとロックも外れる。
#[derive(Debug)]
pub struct DeviceLock {
    _file: File,
}

impl DeviceLock {
    pub fn acquire(timeout: Duration) -> Result<Self> {
        // Linux の /tmp は全員で共有するので、他の利用者のファイルとぶつからない場所を優先する
        let dir = std::env::var_os("XDG_RUNTIME_DIR")
            .map(std::path::PathBuf::from)
            .filter(|d| d.is_dir())
            .unwrap_or_else(std::env::temp_dir);
        let path = dir.join("rustpulsar.lock");
        let file = File::options()
            .create(true)
            .truncate(false)
            .write(true)
            .open(path)?;
        let deadline = Instant::now() + timeout;
        loop {
            match file.try_lock() {
                Ok(()) => return Ok(Self { _file: file }),
                Err(TryLockError::WouldBlock) if Instant::now() < deadline => {
                    std::thread::sleep(Duration::from_millis(50));
                }
                Err(TryLockError::WouldBlock) => return Err(Error::Busy),
                Err(TryLockError::Error(e)) => return Err(e.into()),
            }
        }
    }
}
