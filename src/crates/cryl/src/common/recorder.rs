//! A context that writes down what a step reads and writes, so that the
//! state knows what a secret was made from without the step saying so

use std::cell::RefCell;
use std::collections::BTreeSet;
use std::path::{Component, Path, PathBuf};

use jiff::Timestamp;

use crate::common::{
  Access, Context, CrylResult, Depth, DirectoryListing, Invocation, Listed,
  Renewal, StateFile, Tool, read_listing,
};

/// A [`Context`] that does what the context it wraps does, and writes down
/// the files a step reads and writes through it and the listings it reads
/// them with. Files in the scratch directories of the step are left out,
/// because they are gone when the step is done.
#[derive(Debug)]
pub struct Recorder<'a, C: Context> {
  inner: &'a C,
  recorded: RefCell<Recorded>,
  scratches: RefCell<Vec<PathBuf>>,
  excluded: Vec<PathBuf>,
}

/// What a step read and wrote, as [`Recorder`] wrote it down
#[derive(Debug, Default, PartialEq, Eq)]
pub struct Recorded {
  /// The files it read, by the path it read them with
  pub reads: BTreeSet<PathBuf>,
  /// The files it wrote, by the path it wrote them with
  pub writes: BTreeSet<PathBuf>,
  /// The listings it read files with, each with the directory it is of
  pub listings: Vec<(PathBuf, DirectoryListing)>,
}

impl<'a, C: Context> Recorder<'a, C> {
  /// Write down what goes through `inner`
  pub fn new(inner: &'a C) -> Self {
    Self {
      inner,
      recorded: RefCell::new(Recorded::default()),
      scratches: RefCell::new(Vec::new()),
      excluded: Vec::new(),
    }
  }

  /// Leave `paths` out of the `flat` and `deep` listings the step reads, so
  /// that a step is not made from the files it makes. Listings that name
  /// their files are left as they are.
  #[must_use]
  pub fn excluding(mut self, paths: impl IntoIterator<Item = PathBuf>) -> Self {
    self.excluded = paths.into_iter().map(|path| plain(&path)).collect();
    self
  }

  /// What was written down, without the files in scratch directories
  pub fn finish(self) -> Recorded {
    let scratches = self.scratches.into_inner();
    let lasting = |path: &PathBuf| {
      !scratches.iter().any(|scratch| path.starts_with(scratch))
    };
    let recorded = self.recorded.into_inner();
    Recorded {
      reads: recorded.reads.into_iter().filter(lasting).collect(),
      writes: recorded.writes.into_iter().filter(lasting).collect(),
      listings: recorded.listings,
    }
  }

  fn read_from(&self, path: &Path) {
    self.recorded.borrow_mut().reads.insert(path.to_path_buf());
  }
}

/// The path without the `.` parts, to compare paths that were written
/// differently
fn plain(path: &Path) -> PathBuf {
  path
    .components()
    .filter(|part| !matches!(part, Component::CurDir))
    .collect()
}

impl<C: Context> Context for Recorder<'_, C> {
  fn invocation(&self) -> &Invocation {
    self.inner.invocation()
  }

  fn allow_script(&self) -> bool {
    self.inner.allow_script()
  }

  fn default_state(&self) -> Option<&StateFile> {
    self.inner.default_state()
  }

  fn now(&self) -> Timestamp {
    self.inner.now()
  }

  fn current_directory(&self) -> CrylResult<PathBuf> {
    self.inner.current_directory()
  }

  fn read(&self, path: &Path) -> CrylResult<Vec<u8>> {
    let content = self.inner.read(path)?;
    self.read_from(path);
    Ok(content)
  }

  fn is_file(&self, path: &Path) -> bool {
    self.inner.is_file(path)
  }

  fn is_dir(&self, path: &Path) -> bool {
    self.inner.is_dir(path)
  }

  fn walk(&self, root: &Path, depth: Depth) -> CrylResult<Vec<PathBuf>> {
    self.inner.walk(root, depth)
  }

  fn list_in(
    &self,
    root: &Path,
    listing: &DirectoryListing,
    allow_fail: bool,
  ) -> CrylResult<Vec<(Listed, Vec<u8>)>> {
    let recorded = (root.to_path_buf(), listing.clone());
    let mut current = self.recorded.borrow_mut();
    if !current.listings.contains(&recorded) {
      current.listings.push(recorded);
    }
    drop(current);
    let listed = read_listing(self, root, listing, allow_fail)?;
    if listing.walks().is_none() {
      return Ok(listed);
    }
    Ok(
      listed
        .into_iter()
        .filter(|(listed, _)| {
          !self.excluded.contains(&plain(&root.join(&listed.path)))
        })
        .collect(),
    )
  }

  fn write(
    &self,
    path: &Path,
    content: &[u8],
    access: Access,
    renewal: Renewal,
  ) -> CrylResult<()> {
    let writes = renewal.overwrites() || !self.inner.is_file(path);
    self.inner.write(path, content, access, renewal)?;
    if writes {
      self.recorded.borrow_mut().writes.insert(path.to_path_buf());
    }
    Ok(())
  }

  fn existing(
    &self,
    path: &Path,
    renewal: Renewal,
  ) -> CrylResult<Option<Vec<u8>>> {
    let existing = self.inner.existing(path, renewal)?;
    if existing.is_some() {
      self.read_from(path);
    }
    Ok(existing)
  }

  fn scratch(&self) -> CrylResult<tempfile::TempDir> {
    let scratch = self.inner.scratch()?;
    self
      .scratches
      .borrow_mut()
      .push(scratch.path().to_path_buf());
    Ok(scratch)
  }

  fn enter(&self, path: &Path) -> CrylResult<()> {
    self.inner.enter(path)
  }

  fn tool(&self, name: &str) -> Tool {
    self.inner.tool(name)
  }

  fn tool_path(&self, name: &str) -> Option<PathBuf> {
    self.inner.tool_path(name)
  }
}

#[cfg(test)]
mod tests {
  use super::*;
  use crate::common::DiskContext;
  use tempfile::TempDir;

  #[test]
  fn test_what_a_step_reads_and_writes_is_written_down() -> anyhow::Result<()> {
    let temp = TempDir::new()?;
    let path = |name: &str| temp.path().join(name);
    std::fs::write(path("input"), "a")?;
    std::fs::create_dir(path("listed"))?;
    std::fs::write(path("listed/file"), "b")?;
    std::fs::write(path("kept"), "c")?;
    let context = DiskContext::default();
    let recorder = Recorder::new(&context);

    recorder.read(&path("input"))?;
    recorder.list_in(&path("listed"), &DirectoryListing::Deep, false)?;
    recorder.existing(&path("missing"), Renewal::Keep)?;
    recorder.write(&path("output"), b"d", Access::Private, Renewal::Keep)?;
    recorder.write(&path("kept"), b"e", Access::Private, Renewal::Keep)?;

    assert_eq!(
      recorder.finish(),
      Recorded {
        reads: BTreeSet::from([path("input"), path("listed/file")]),
        writes: BTreeSet::from([path("output")]),
        listings: vec![(path("listed"), DirectoryListing::Deep)],
      }
    );
    assert_eq!(std::fs::read_to_string(path("kept"))?, "c");
    Ok(())
  }

  #[test]
  fn test_scratch_files_are_left_out() -> anyhow::Result<()> {
    let context = DiskContext::default();
    let recorder = Recorder::new(&context);

    let scratch = recorder.scratch()?;
    let file = scratch.path().join("file");
    recorder.write(&file, b"a", Access::Private, Renewal::Replace)?;
    recorder.read(&file)?;

    assert_eq!(recorder.finish(), Recorded::default());
    Ok(())
  }
}
