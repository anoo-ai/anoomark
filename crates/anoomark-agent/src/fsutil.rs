// SPDX-License-Identifier: AGPL-3.0-only
// Copyright (c) 2026 ANOO Intelligence, LLC

//! Durable file writes.

use std::fs::{self, File};
use std::io::{self, Write};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};

/// Numbers temporary files so that two writers of the same target never
/// share one: with a shared name, one writer's rename can take the other's
/// file away and fail with "not found".
static NEXT_TMP: AtomicU64 = AtomicU64::new(0);

/// Write `bytes` to `target` so that after a crash or power cut the file
/// holds either the old or the new content: write a temporary file, flush
/// it to disk, rename it over the target, then flush the directory entry.
pub fn write_atomic(target: &Path, bytes: &[u8]) -> io::Result<()> {
    let mut os = target.as_os_str().to_os_string();
    let n = NEXT_TMP.fetch_add(1, Ordering::Relaxed);
    os.push(format!(".{}.{n}.tmp", std::process::id()));
    let tmp = PathBuf::from(os);
    let written = (|| -> io::Result<()> {
        let mut file = File::create(&tmp)?;
        file.write_all(bytes)?;
        file.sync_all()
    })();
    if let Err(e) = written {
        let _ = fs::remove_file(&tmp);
        return Err(e);
    }
    fs::rename(&tmp, target)?;
    sync_dir(target.parent().unwrap_or(Path::new(".")))
}

/// Flush a directory's entries (new, renamed or removed files) to disk.
/// On Windows, NTFS journals the rename itself and a directory cannot be
/// opened as a file, so this does nothing there.
pub fn sync_dir(dir: &Path) -> io::Result<()> {
    #[cfg(unix)]
    {
        let dir = if dir.as_os_str().is_empty() {
            Path::new(".")
        } else {
            dir
        };
        File::open(dir)?.sync_all()?;
    }
    #[cfg(not(unix))]
    let _ = dir;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn replaces_content_and_leaves_no_temp_file() {
        let dir = tempfile::tempdir().unwrap();
        let p = dir.path().join("a.json");
        write_atomic(&p, b"one").unwrap();
        write_atomic(&p, b"two").unwrap();
        assert_eq!(fs::read(&p).unwrap(), b"two");
        assert_eq!(fs::read_dir(dir.path()).unwrap().count(), 1);
    }
}
