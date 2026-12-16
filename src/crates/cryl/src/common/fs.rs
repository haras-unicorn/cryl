//! Files on disk: writing them atomically, walking directories, and keeping
//! listed paths inside their directory

use std::collections::HashSet;
use std::io::Write;
use std::os::unix::fs::PermissionsExt;
use std::path::{Component, Path, PathBuf};

use super::{CrylResult, Depth};

/// Write `content` to `path` atomically, with its parent directories:
/// through a temporary file next to it that is renamed over it. A `public`
/// file is readable by everyone (644), and any other only by its owner (600).
pub fn save_atomic(
  path: &Path,
  content: &[u8],
  public: bool,
) -> CrylResult<()> {
  let parent = match path.parent() {
    Some(parent) if !parent.as_os_str().is_empty() => parent,
    _ => Path::new("."),
  };
  std::fs::create_dir_all(parent)?;

  let mut temporary = tempfile::NamedTempFile::new_in(parent)?;
  let mode = if public { 0o644 } else { 0o600 };
  temporary
    .as_file()
    .set_permissions(std::fs::Permissions::from_mode(mode))?;
  temporary.write_all(content)?;
  temporary.persist(path).map_err(|error| error.error)?;
  Ok(())
}

/// The files under the directory `root`, as paths relative to it: the ones
/// in it, or with [`Depth::Deep`] also the ones in its subdirectories. A deep
/// walk enters every directory once, so a symbolic link loop ends.
pub fn walk_directory(root: &Path, depth: Depth) -> CrylResult<Vec<PathBuf>> {
  let mut files = Vec::new();
  let mut visited = HashSet::new();
  walk_into(root, Path::new(""), depth, &mut visited, &mut files)?;
  files.sort();
  Ok(files)
}

/// `path` without `.` components, refused when it is absolute or climbs out
/// with `..`, so joining it to a directory stays inside that directory
pub fn relative_inside(path: &Path) -> CrylResult<PathBuf> {
  let mut relative = PathBuf::new();
  for component in path.components() {
    match component {
      Component::CurDir => {}
      Component::Normal(part) => relative.push(part),
      Component::ParentDir | Component::RootDir | Component::Prefix(_) => {
        return Err(super::CrylError::Validation(format!(
          "Path {path:?} has to be relative and stay inside its directory"
        )));
      }
    }
  }
  Ok(relative)
}

fn walk_into(
  directory: &Path,
  prefix: &Path,
  depth: Depth,
  visited: &mut HashSet<PathBuf>,
  files: &mut Vec<PathBuf>,
) -> CrylResult<()> {
  if !visited.insert(directory.canonicalize()?) {
    return Ok(());
  }
  for entry in directory.read_dir()? {
    let path = entry?.path();
    let Some(name) = path.file_name() else {
      continue;
    };
    let relative = prefix.join(name);
    if path.is_file() {
      files.push(relative);
    } else if path.is_dir() && depth == Depth::Deep {
      walk_into(&path, &relative, depth, visited, files)?;
    }
  }
  Ok(())
}

#[cfg(test)]
mod tests {
  use super::*;
  use tempfile::TempDir;

  fn mode(path: &Path) -> u32 {
    std::fs::metadata(path).unwrap().permissions().mode() & 0o777
  }

  #[test]
  fn test_save_atomic_private() {
    let temp = TempDir::new().unwrap();
    let path = temp.path().join("test");

    save_atomic(&path, b"content", false).unwrap();

    assert_eq!(std::fs::read_to_string(&path).unwrap(), "content");
    assert_eq!(mode(&path), 0o600);
  }

  #[test]
  fn test_save_atomic_public_in_a_new_subdirectory() {
    let temp = TempDir::new().unwrap();
    let path = temp.path().join("subdir").join("test");

    save_atomic(&path, b"content", true).unwrap();

    assert_eq!(std::fs::read_to_string(&path).unwrap(), "content");
    assert_eq!(mode(&path), 0o644);
  }

  #[test]
  fn test_save_atomic_overwrites_and_leaves_nothing_else() {
    let temp = TempDir::new().unwrap();
    let path = temp.path().join("secrets.enc.yaml");
    std::fs::write(temp.path().join("secrets.enc.tmp"), "unrelated").unwrap();
    std::fs::write(&path, "original").unwrap();

    save_atomic(&path, b"new", false).unwrap();

    assert_eq!(std::fs::read_to_string(&path).unwrap(), "new");
    assert_eq!(
      std::fs::read_to_string(temp.path().join("secrets.enc.tmp")).unwrap(),
      "unrelated"
    );
    assert_eq!(std::fs::read_dir(temp.path()).unwrap().count(), 2);
  }

  #[test]
  fn test_walk_flat_and_deep() {
    let temp = TempDir::new().unwrap();
    std::fs::write(temp.path().join("a.txt"), "a").unwrap();
    std::fs::create_dir(temp.path().join("sub")).unwrap();
    std::fs::write(temp.path().join("sub/nested.txt"), "b").unwrap();

    assert_eq!(
      walk_directory(temp.path(), Depth::Flat).unwrap(),
      [PathBuf::from("a.txt")]
    );
    assert_eq!(
      walk_directory(temp.path(), Depth::Deep).unwrap(),
      [PathBuf::from("a.txt"), PathBuf::from("sub/nested.txt")]
    );
  }

  #[test]
  fn test_walk_empty_and_missing() {
    let temp = TempDir::new().unwrap();
    assert!(walk_directory(temp.path(), Depth::Deep).unwrap().is_empty());
    assert!(walk_directory(&temp.path().join("missing"), Depth::Flat).is_err());
  }

  #[test]
  fn test_walk_follows_symbolic_links_to_files() {
    let temp = TempDir::new().unwrap();
    std::fs::write(temp.path().join("target.txt"), "content").unwrap();
    std::os::unix::fs::symlink(
      temp.path().join("target.txt"),
      temp.path().join("link.txt"),
    )
    .unwrap();

    assert_eq!(
      walk_directory(temp.path(), Depth::Flat).unwrap(),
      [PathBuf::from("link.txt"), PathBuf::from("target.txt")]
    );
  }

  #[test]
  fn test_walk_deep_ends_on_symbolic_link_loop() {
    let temp = TempDir::new().unwrap();
    let sub = temp.path().join("sub");
    std::fs::create_dir(&sub).unwrap();
    std::fs::write(sub.join("file.txt"), "a").unwrap();
    std::os::unix::fs::symlink(temp.path(), sub.join("loop")).unwrap();

    assert_eq!(
      walk_directory(temp.path(), Depth::Deep).unwrap(),
      [PathBuf::from("sub/file.txt")]
    );
  }

  #[test]
  fn test_relative_inside() {
    assert_eq!(
      relative_inside(Path::new("./a/./b")).unwrap(),
      PathBuf::from("a/b")
    );
    assert!(relative_inside(Path::new("../a")).is_err());
    assert!(relative_inside(Path::new("/a")).is_err());
  }
}
