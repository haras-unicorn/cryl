//! What the mount table says about the file system a path is on, to know
//! whether its files stay in memory. Only the tests use it, to check that
//! their temporary files are in memory.

use std::path::Path;

use super::{CrylError, CrylResult};

/// Where the kernel lists the mounts of this process
const MOUNT_TABLE: &str = "/proc/self/mountinfo";

/// File system types that keep their files in memory
const MEMORY_FILESYSTEMS: &[&str] = &["tmpfs", "ramfs"];

/// The file system a path is on
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Mount {
  /// The type of the file system, for example `tmpfs` or `btrfs`
  pub filesystem: String,
}

impl Mount {
  /// The mount `path` is on, read from the table of this process
  pub fn of(path: &Path) -> CrylResult<Self> {
    let canonical = path.canonicalize()?;
    let table = std::fs::read_to_string(MOUNT_TABLE)?;
    Self::in_table(&table, &canonical).ok_or_else(|| {
      CrylError::Sandbox(format!("{} is on no mount", canonical.display()))
    })
  }

  /// The mount `path` is on, in `table` in the format of
  /// `/proc/<pid>/mountinfo`. When mounts are stacked, the innermost and
  /// latest one is it.
  fn in_table(table: &str, path: &Path) -> Option<Self> {
    table
      .lines()
      .filter_map(|line| {
        let (mount, file_system) = line.split_once(" - ")?;
        let mount_point = mount.split(' ').nth(4)?.replace("\\040", " ");
        let filesystem = file_system.split(' ').next()?.to_string();
        let mount_point = Path::new(&mount_point);
        path
          .starts_with(mount_point)
          .then(|| (mount_point.components().count(), Self { filesystem }))
      })
      .max_by_key(|(depth, _)| *depth)
      .map(|(_, mount)| mount)
  }

  /// Whether the files are in memory
  pub fn in_memory(&self) -> bool {
    MEMORY_FILESYSTEMS.contains(&self.filesystem.as_str())
  }
}

#[cfg(test)]
mod tests {
  use super::*;

  const TABLE: &str = "\
36 35 0:30 / / rw,relatime - btrfs /dev/mapper/root rw,ssd,subvol=/root
40 36 0:31 / /run rw,nosuid,nodev - tmpfs tmpfs rw,mode=755
41 40 0:32 / /run/user/1000 rw,nosuid,nodev,relatime - tmpfs tmpfs rw,mode=700
43 36 0:34 / /ram rw - ramfs ramfs rw
44 36 0:35 / /with\\040space rw - tmpfs tmpfs rw
45 41 0:36 / /run/user/1000/stacked rw - btrfs /dev/x rw
46 41 0:37 / /run/user/1000/stacked rw - ramfs ramfs rw
";

  fn mount(path: &str) -> Option<Mount> {
    Mount::in_table(TABLE, Path::new(path))
  }

  #[test]
  fn test_disk_is_not_in_memory() {
    let mount = mount("/home/user").unwrap();
    assert_eq!(mount.filesystem, "btrfs");
    assert!(!mount.in_memory());
  }

  #[test]
  fn test_tmpfs_and_ramfs_are_in_memory() {
    assert!(mount("/run/user/1000/cryl").is_some_and(|m| m.in_memory()));
    assert!(mount("/ram/run").is_some_and(|m| m.in_memory()));
  }

  #[test]
  fn test_innermost_and_latest_mount_wins() {
    let stacked = mount("/run/user/1000/stacked/x").unwrap();
    assert_eq!(stacked.filesystem, "ramfs");
    let sibling = mount("/run/user/10000").unwrap();
    assert_eq!(sibling.filesystem, "tmpfs");
  }

  #[test]
  fn test_spaces_in_mount_points() {
    assert!(mount("/with space/x").is_some_and(|m| m.in_memory()));
  }

  #[test]
  fn test_path_on_no_mount() {
    assert_eq!(Mount::in_table("", Path::new("/x")), None);
  }

  #[test]
  fn test_of_reads_the_mount_table() -> anyhow::Result<()> {
    let mount = Mount::of(Path::new("/proc"))?;
    assert_eq!(mount.filesystem, "proc");
    Ok(())
  }
}
