//! What steps run in: settings of the run, and the operations steps share

use std::collections::HashMap;
use std::io::Write;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};

use jiff::Timestamp;

use crate::common::{
  Access, Characters, CrylError, CrylResult, Depth, DirectoryListing, Format,
  Listed, Renewal, StateFile, random_string, save_atomic, walk_directory,
};

/// What a step can use while it runs: settings of the run it is part of, and
/// the operations steps share.
///
/// Steps go through this instead of the filesystem, so that one day a context
/// can keep files in memory and cryl writes nothing to disk, and so that what
/// a step reads and writes can be kept track of. Tools only ever get files
/// from [`Context::scratch`] or their standard input, which the step fills
/// through the context.
pub trait Context {
  /// How cryl was started
  fn invocation(&self) -> &Invocation;

  /// Whether the run allows steps that run scripts
  fn allow_script(&self) -> bool;

  /// The state file of steps that do not name their own, if the run has one
  fn default_state(&self) -> Option<&StateFile>;

  /// The time now. A context can make its own, for example to be
  /// deterministic in a test.
  fn now(&self) -> Timestamp;

  /// The working directory, which relative paths are relative to
  fn current_directory(&self) -> CrylResult<PathBuf>;

  /// Read a whole file
  fn read(&self, path: &Path) -> CrylResult<Vec<u8>>;

  /// Whether there is a file at `path`
  fn is_file(&self, path: &Path) -> bool;

  /// Whether there is a directory at `path`
  fn is_dir(&self, path: &Path) -> bool;

  /// The files under the directory `root`, as `depth` says, as paths
  /// relative to it
  fn walk(&self, root: &Path, depth: Depth) -> CrylResult<Vec<PathBuf>>;

  /// Read the files `listing` names in the working directory, by what the
  /// step calls them. A listed file that is missing is an error.
  fn list(
    &self,
    listing: &DirectoryListing,
  ) -> CrylResult<Vec<(Listed, Vec<u8>)>>
  where
    Self: Sized,
  {
    self.list_in(Path::new("."), listing, false)
  }

  /// Read the files `listing` names under the directory `root`, by what the
  /// step calls them. With `allow_fail`, files that are missing are left out.
  fn list_in(
    &self,
    root: &Path,
    listing: &DirectoryListing,
    allow_fail: bool,
  ) -> CrylResult<Vec<(Listed, Vec<u8>)>>
  where
    Self: Sized,
  {
    read_listing(self, root, listing, allow_fail)
  }

  /// Write a file atomically, creating its parent directories, unless it
  /// already exists and `renewal` is [`Renewal::Keep`]
  fn write(
    &self,
    path: &Path,
    content: &[u8],
    access: Access,
    renewal: Renewal,
  ) -> CrylResult<()>;

  /// The content of the file at `path` when a step must keep it: it exists and
  /// `renewal` is not [`Renewal::Replace`]. A step that derives one file from
  /// another, like a public key from a private one, derives from this instead
  /// of generating anew.
  ///
  /// A step with nothing to derive from, like a random key, has no key to
  /// keep: it must treat [`Renewal::Reissue`] as [`Renewal::Replace`].
  fn existing(
    &self,
    path: &Path,
    renewal: Renewal,
  ) -> CrylResult<Option<Vec<u8>>>;

  /// A temporary directory for tools that only write their output to files.
  /// It is removed when the returned value is dropped.
  fn scratch(&self) -> CrylResult<tempfile::TempDir>;

  /// Make the directory `path`, with its parents, and make it the working
  /// directory of what follows. A relative path is relative to the current
  /// working directory.
  fn enter(&self, path: &Path) -> CrylResult<()>;

  /// Start building a call to the tool `name`, found on `PATH`
  fn tool(&self, name: &str) -> Tool;

  /// The canonical path of the binary of the tool `name`, if it is on `PATH`
  fn tool_path(&self, name: &str) -> Option<PathBuf>;

  /// A random string of `length` characters of the kind `characters`. A
  /// context can make its own, for example to be deterministic in a test.
  fn random(&self, characters: Characters, length: usize) -> CrylResult<String>
  where
    Self: Sized,
  {
    random_string(self, characters, length)
  }

  /// Write a private file and the public file derived from it so that they
  /// always belong together.
  ///
  /// With [`Renewal::Keep`], an existing private file is kept, and the public
  /// file is derived from it only when it is missing, so a salted hash or a
  /// signed certificate does not change on every run. With
  /// [`Renewal::Reissue`], the private file is kept and the public file is
  /// derived from it again. Otherwise `generate` makes a new pair and both
  /// files are overwritten.
  fn write_pair<G, D>(
    &self,
    private: &Path,
    public: &Path,
    renewal: Renewal,
    generate: G,
    derive: D,
  ) -> CrylResult<()>
  where
    Self: Sized,
    G: FnOnce() -> CrylResult<(Vec<u8>, Vec<u8>)>,
    D: FnOnce(&[u8]) -> CrylResult<Vec<u8>>,
  {
    if let Some(kept) = self.existing(private, renewal)? {
      let public_missing = self.existing(public, Renewal::Keep)?.is_none();
      if renewal == Renewal::Reissue || public_missing {
        let derived = derive(&kept)?;
        self.write(public, &derived, Access::Public, Renewal::Replace)?;
      }
      return Ok(());
    }

    let (private_content, public_content) = generate()?;
    self.write(private, &private_content, Access::Private, Renewal::Replace)?;
    self.write(public, &public_content, Access::Public, Renewal::Replace)
  }
}

/// The [`Context`] that reads and writes files on disk, relative to the
/// current working directory
#[derive(Debug, Default)]
pub struct DiskContext {
  allow_script: bool,
  invocation: Invocation,
  state: Option<StateFile>,
}

/// How cryl was started, as the user started it. Inside the sandbox this is
/// handed over from outside, because the sandbox has its own working
/// directory and environment.
#[derive(Debug, Default, Clone)]
pub struct Invocation {
  /// The command line, space delimited
  pub command_line: String,
  /// The canonical working directory cryl was started in
  pub working_directory: String,
  /// The environment cryl was started with
  pub environment: HashMap<String, String>,
  /// The specification of the run, when there is one
  pub specification: Option<SpecificationSource>,
}

/// The text of a specification as it was read, before any substitution
#[derive(Debug, Clone)]
pub struct SpecificationSource {
  /// The text
  pub content: String,
  /// The format it is written in
  pub format: Format,
}

/// A tool to run, built up with [`Tool::arg`] and [`Tool::stdin`] and started
/// with [`Tool::run`]
#[derive(Debug)]
pub struct Tool {
  name: String,
  command: Command,
  stdin: Option<Vec<u8>>,
}

impl DiskContext {
  /// Make the context of a run
  pub fn new(allow_script: bool, invocation: Invocation) -> Self {
    Self {
      allow_script,
      invocation,
      state: None,
    }
  }

  /// Make the context use `state` for the steps that do not name their own
  /// state file
  pub fn with_state(mut self, state: Option<StateFile>) -> Self {
    self.state = state;
    self
  }
}

impl Context for DiskContext {
  fn invocation(&self) -> &Invocation {
    &self.invocation
  }

  fn allow_script(&self) -> bool {
    self.allow_script
  }

  fn default_state(&self) -> Option<&StateFile> {
    self.state.as_ref()
  }

  fn now(&self) -> Timestamp {
    Timestamp::now()
  }

  fn current_directory(&self) -> CrylResult<PathBuf> {
    Ok(std::env::current_dir()?)
  }

  fn read(&self, path: &Path) -> CrylResult<Vec<u8>> {
    Ok(std::fs::read(path)?)
  }

  fn is_file(&self, path: &Path) -> bool {
    path.is_file()
  }

  fn is_dir(&self, path: &Path) -> bool {
    path.is_dir()
  }

  fn walk(&self, root: &Path, depth: Depth) -> CrylResult<Vec<PathBuf>> {
    walk_directory(root, depth)
  }

  fn write(
    &self,
    path: &Path,
    content: &[u8],
    access: Access,
    renewal: Renewal,
  ) -> CrylResult<()> {
    if !renewal.overwrites() && path.exists() {
      return Ok(());
    }
    save_atomic(path, content, access == Access::Public)
  }

  fn existing(
    &self,
    path: &Path,
    renewal: Renewal,
  ) -> CrylResult<Option<Vec<u8>>> {
    if renewal.replaces() {
      return Ok(None);
    }
    match std::fs::read(path) {
      Ok(content) => Ok(Some(content)),
      Err(error) if error.kind() == std::io::ErrorKind::NotFound => Ok(None),
      Err(error) => Err(error.into()),
    }
  }

  fn scratch(&self) -> CrylResult<tempfile::TempDir> {
    Ok(tempfile::tempdir()?)
  }

  fn enter(&self, path: &Path) -> CrylResult<()> {
    std::fs::create_dir_all(path)?;
    std::env::set_current_dir(path)?;
    Ok(())
  }

  fn tool(&self, name: &str) -> Tool {
    Tool {
      name: name.to_string(),
      command: Command::new(name),
      stdin: None,
    }
  }

  fn tool_path(&self, name: &str) -> Option<PathBuf> {
    let found = which::which(name).ok()?;
    std::fs::canonicalize(found).ok()
  }
}

/// Read the files `listing` names under `root` through `context`, by what the
/// step calls them. With `allow_fail`, files that are missing are left out.
/// This is what [`Context::list_in`] does, for contexts that add to it.
pub fn read_listing<C: Context>(
  context: &C,
  root: &Path,
  listing: &DirectoryListing,
  allow_fail: bool,
) -> CrylResult<Vec<(Listed, Vec<u8>)>> {
  let walked = match listing.walks() {
    Some(depth) => context.walk(root, depth)?,
    None => Vec::new(),
  };
  let mut files = Vec::new();
  for listed in listing.resolve(walked)? {
    let path = root.join(&listed.path);
    if context.is_file(&path) {
      files.push((listed, context.read(&path)?));
    } else if !allow_fail {
      return Err(CrylError::DirectoryListing(listed.path));
    }
  }
  Ok(files)
}

impl Tool {
  /// Add an argument
  pub fn arg<S: AsRef<std::ffi::OsStr>>(mut self, arg: S) -> Self {
    self.command.arg(arg);
    self
  }

  /// Set an environment variable of the tool, which it gets on top of the
  /// environment of cryl. Never put a secret itself in it, but the path of a
  /// file in a [`Context::scratch`] directory that holds it.
  pub fn env<K: AsRef<std::ffi::OsStr>, V: AsRef<std::ffi::OsStr>>(
    mut self,
    name: K,
    value: V,
  ) -> Self {
    self.command.env(name, value);
    self
  }

  /// Feed `input` to the tool's standard input
  pub fn stdin<B: Into<Vec<u8>>>(mut self, input: B) -> Self {
    self.stdin = Some(input.into());
    self
  }

  /// Run the tool and return what it printed to standard output.
  ///
  /// Standard input is fed from its own thread, so a tool that writes a lot
  /// before it reads everything cannot deadlock against us. The error and the
  /// log name only the tool and not its arguments or output, because they can
  /// carry secrets.
  pub fn run(mut self) -> CrylResult<Vec<u8>> {
    tracing::debug!(tool = self.name, "Running the tool");
    let stdin = if self.stdin.is_some() {
      Stdio::piped()
    } else {
      Stdio::null()
    };
    let mut child = self
      .command
      .stdin(stdin)
      .stdout(Stdio::piped())
      .stderr(Stdio::piped())
      .spawn()?;

    let writer = match (self.stdin.take(), child.stdin.take()) {
      (Some(input), Some(mut pipe)) => {
        Some(std::thread::spawn(move || pipe.write_all(&input)))
      }
      _ => None,
    };

    let output = child.wait_with_output()?;
    tracing::debug!(
      tool = self.name,
      exit_code = output.status.code(),
      "The tool finished"
    );
    if !output.status.success() {
      return Err(CrylError::ToolExecution {
        tool: self.name,
        exit_code: output.status.code().unwrap_or(-1),
        stderr: String::from_utf8_lossy(&output.stderr).to_string(),
      });
    }

    if let Some(writer) = writer {
      writer.join().map_err(|_| {
        std::io::Error::other(format!("feeding {} panicked", self.name))
      })??;
    }

    Ok(output.stdout)
  }
}

#[cfg(test)]
mod tests {
  use super::*;
  use std::os::unix::fs::PermissionsExt;
  use tempfile::TempDir;

  #[test]
  fn test_tool_returns_stdout() -> anyhow::Result<()> {
    let output = DiskContext::default().tool("printf").arg("hello").run()?;
    assert_eq!(output, b"hello");
    Ok(())
  }

  #[test]
  fn test_tool_gets_its_environment() -> anyhow::Result<()> {
    let output = DiskContext::default()
      .tool("printenv")
      .arg("CRYL_TEST_VARIABLE")
      .env("CRYL_TEST_VARIABLE", "value")
      .run()?;
    assert_eq!(output, b"value\n");
    Ok(())
  }

  #[test]
  fn test_tool_feeds_stdin() -> anyhow::Result<()> {
    let output = DiskContext::default().tool("cat").stdin("piped").run()?;
    assert_eq!(output, b"piped");
    Ok(())
  }

  #[test]
  fn test_tool_path_is_canonical() {
    let context = DiskContext::default();
    let path = context.tool_path("sh");
    assert!(path.is_some_and(|path| path.is_absolute()));
    assert_eq!(context.tool_path("no-such-tool-in-cryl"), None);
  }

  #[test]
  fn test_tool_failure_names_only_the_tool() -> anyhow::Result<()> {
    let result = DiskContext::default()
      .tool("sh")
      .arg("-c")
      .arg("echo oops >&2; exit 3")
      .run();
    match result {
      Err(CrylError::ToolExecution {
        tool,
        exit_code,
        stderr,
      }) => {
        assert_eq!(tool, "sh");
        assert_eq!(exit_code, 3);
        assert_eq!(stderr, "oops\n");
        Ok(())
      }
      other => anyhow::bail!("expected a tool failure, got {other:?}"),
    }
  }

  #[test]
  fn test_write_sets_access() -> anyhow::Result<()> {
    let temp = TempDir::new()?;
    let private = temp.path().join("private");
    let public = temp.path().join("public");

    let context = DiskContext::default();
    context.write(&private, b"a", Access::Private, Renewal::Keep)?;
    context.write(&public, b"b", Access::Public, Renewal::Keep)?;

    let mode = |path: &Path| -> anyhow::Result<u32> {
      Ok(std::fs::metadata(path)?.permissions().mode() & 0o777)
    };
    assert_eq!(mode(&private)?, 0o600);
    assert_eq!(mode(&public)?, 0o644);
    Ok(())
  }

  #[test]
  fn test_existing_unless_replaced() -> anyhow::Result<()> {
    let temp = TempDir::new()?;
    let path = temp.path().join("file");
    let context = DiskContext::default();
    let old = Some(b"old".to_vec());

    assert_eq!(context.existing(&path, Renewal::Keep)?, None);
    std::fs::write(&path, "old")?;
    assert_eq!(context.existing(&path, Renewal::Keep)?, old);
    assert_eq!(context.existing(&path, Renewal::Reissue)?, old);
    assert_eq!(context.existing(&path, Renewal::Replace)?, None);
    Ok(())
  }

  #[test]
  fn test_write_pair() -> anyhow::Result<()> {
    let temp = TempDir::new()?;
    let private = temp.path().join("private");
    let public = temp.path().join("public");
    let context = DiskContext::default();
    let pair = |renewal: Renewal, new: &'static str| {
      context.write_pair(
        &private,
        &public,
        renewal,
        || Ok((new.as_bytes().to_vec(), format!("{new}-public").into())),
        |kept| Ok([kept, b"-derived"].concat()),
      )
    };

    pair(Renewal::Keep, "first")?;
    assert_eq!(std::fs::read_to_string(&private)?, "first");
    assert_eq!(std::fs::read_to_string(&public)?, "first-public");

    pair(Renewal::Keep, "second")?;
    assert_eq!(std::fs::read_to_string(&private)?, "first");
    assert_eq!(std::fs::read_to_string(&public)?, "first-public");

    std::fs::remove_file(&public)?;
    pair(Renewal::Keep, "third")?;
    assert_eq!(std::fs::read_to_string(&private)?, "first");
    assert_eq!(std::fs::read_to_string(&public)?, "first-derived");

    pair(Renewal::Reissue, "fourth")?;
    assert_eq!(std::fs::read_to_string(&private)?, "first");
    assert_eq!(std::fs::read_to_string(&public)?, "first-derived");

    std::fs::write(&public, "stale")?;
    pair(Renewal::Reissue, "fifth")?;
    assert_eq!(std::fs::read_to_string(&private)?, "first");
    assert_eq!(std::fs::read_to_string(&public)?, "first-derived");

    pair(Renewal::Replace, "sixth")?;
    assert_eq!(std::fs::read_to_string(&private)?, "sixth");
    assert_eq!(std::fs::read_to_string(&public)?, "sixth-public");
    Ok(())
  }

  fn files(names: &[(&str, &str)]) -> anyhow::Result<TempDir> {
    let temp = TempDir::new()?;
    for (name, content) in names {
      let path = temp.path().join(name);
      if let Some(parent) = path.parent() {
        std::fs::create_dir_all(parent)?;
      }
      std::fs::write(path, content)?;
    }
    Ok(temp)
  }

  fn joined(files: Vec<(Listed, Vec<u8>)>) -> Vec<(String, String)> {
    files
      .into_iter()
      .map(|(listed, content)| {
        (
          listed.name.joined("/"),
          String::from_utf8_lossy(&content).to_string(),
        )
      })
      .collect()
  }

  #[test]
  fn test_list_reads_what_the_listing_names() -> anyhow::Result<()> {
    let temp = files(&[("a", "1"), ("sub/b", "2")])?;
    let context = DiskContext::default();
    let list = |listing| context.list_in(temp.path(), &listing, false);
    let pair = |name: &str, content: &str| (name.into(), content.into());

    assert_eq!(joined(list(DirectoryListing::Flat)?), [pair("a", "1")]);
    assert_eq!(
      joined(list(DirectoryListing::Deep)?),
      [pair("a", "1"), pair("sub/b", "2")]
    );
    assert_eq!(
      joined(list(DirectoryListing::List(vec!["sub/b".into()]))?),
      [pair("sub/b", "2")]
    );
    let map = DirectoryListing::Map([("KEY".into(), "sub/b".into())].into());
    assert_eq!(joined(list(map)?), [pair("KEY", "2")]);
    Ok(())
  }

  #[test]
  fn test_list_misses_files_unless_allowed() -> anyhow::Result<()> {
    let temp = files(&[("sub/b", "2")])?;
    let context = DiskContext::default();
    let missing = DirectoryListing::List(vec!["ghost".into(), "sub".into()]);

    assert!(matches!(
      context.list_in(temp.path(), &missing, false),
      Err(CrylError::DirectoryListing(_))
    ));
    assert!(context.list_in(temp.path(), &missing, true)?.is_empty());
    Ok(())
  }

  #[test]
  fn test_list_reads_only_listed_files() -> anyhow::Result<()> {
    let temp = files(&[("wanted", "a"), ("unreadable/file", "b")])?;
    let unreadable = temp.path().join("unreadable");
    std::fs::set_permissions(&unreadable, std::fs::Permissions::from_mode(0))?;

    let listing = DirectoryListing::List(vec!["wanted".into()]);
    let result = DiskContext::default().list_in(temp.path(), &listing, false);

    std::fs::set_permissions(
      &unreadable,
      std::fs::Permissions::from_mode(0o755),
    )?;
    assert_eq!(joined(result?), [("wanted".into(), "a".into())]);
    Ok(())
  }

  #[test]
  fn test_write_keeps_existing_when_kept() -> anyhow::Result<()> {
    let temp = TempDir::new()?;
    let path = temp.path().join("file");
    std::fs::write(&path, "old")?;

    let context = DiskContext::default();
    context.write(&path, b"new", Access::Private, Renewal::Keep)?;
    assert_eq!(std::fs::read_to_string(&path)?, "old");

    context.write(&path, b"newer", Access::Private, Renewal::Reissue)?;
    assert_eq!(std::fs::read_to_string(&path)?, "newer");

    context.write(&path, b"newest", Access::Private, Renewal::Replace)?;
    assert_eq!(std::fs::read_to_string(&path)?, "newest");
    Ok(())
  }
}
