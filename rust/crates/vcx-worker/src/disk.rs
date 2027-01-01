//! The disk's free space: under a floor, each turn's agent is told, so it writes nothing large blindly.

use crate::recall::MARKER;
use std::ffi::CString;
use std::os::unix::ffi::OsStrExt;
use std::path::{Path, PathBuf};

/// Bytes as macOS counts them, so the figure matches Finder's units.
const GB: u64 = 1_000_000_000;
/// Between this and 20 GB the sweeper cleans on its own (`mac.sweeper-low`), without a word to him.
const LOW_DISK: u64 = 10 * GB;
/// A test worker's disk has the free bytes this file of its runtime home holds, and is never low without it.
pub const TEST_FREE: &str = "disk-free";

pub enum Probe {
    /// The volume this folder is on.
    Volume(PathBuf),
    Flag(PathBuf),
}

impl Probe {
    /// The note for a turn that starts now; none while there is room, or when the disk cannot be read.
    pub fn note(&self) -> Option<String> {
        low_note(self.free()?)
    }

    fn free(&self) -> Option<u64> {
        match self {
            Probe::Volume(folder) => free_bytes(folder),
            Probe::Flag(file) => std::fs::read_to_string(file).ok()?.trim().parse().ok(),
        }
    }
}

fn free_bytes(folder: &Path) -> Option<u64> {
    let path = CString::new(folder.as_os_str().as_bytes()).ok()?;
    let mut stats: libc::statfs = unsafe { std::mem::zeroed() };
    // `statfs`, not `statvfs`: macOS counts blocks on 32 bits in the latter.
    (unsafe { libc::statfs(path.as_ptr(), &mut stats) } == 0).then(|| stats.f_bavail * u64::from(stats.f_bsize))
}

fn low_note(free: u64) -> Option<String> {
    (free < LOW_DISK).then(|| {
        format!(
            "{MARKER} Low disk: {:.1} GB free, under {} GB. Only a reminder: mention it in one short line of the reply, never as a Session task, a todo or the Next. Avoid large downloads, builds and copies the request does not need, and delete nothing of his to make room without asking.",
            free as f64 / GB as f64,
            LOW_DISK / GB
        )
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn warns_under_the_floor_only() {
        let (low, room) = (low_note(LOW_DISK - 1), low_note(LOW_DISK));

        assert!(low.is_some_and(|note| note.starts_with(MARKER)));
        assert_eq!(room, None);
    }

    #[test]
    fn reads_the_free_space_of_a_real_volume() {
        let free = Probe::Volume(std::env::temp_dir()).free();

        assert!(free.is_some_and(|free| free > 0));
    }
}
