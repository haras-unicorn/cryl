use std::collections::HashMap;
use std::io::Write;
use std::path::Path;
use std::process::{Command, Stdio};

use crate::common::{CrylError, CrylResult, Format, save_atomic};

/// What a step can use while it runs: settings of the run it is part of, and
/// the operations steps share
#[derive(Debug, Default)]
pub struct Context {
  allow_script: bool,
  invocation: Invocation,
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

/// Who may read a file a step writes
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Access {
  /// Only the owner (600)
  Private,
  /// Everyone (644)
  Public,
}

/// A tool to run, built up with [`Tool::arg`] and [`Tool::stdin`] and started
/// with [`Tool::run`]
#[derive(Debug)]
pub struct Tool {
  name: String,
  command: Command,
  stdin: Option<Vec<u8>>,
}

impl Context {
  /// Make the context of a run
  pub fn new(allow_script: bool, invocation: Invocation) -> Self {
    Self {
      allow_script,
      invocation,
    }
  }

  /// How cryl was started
  pub fn invocation(&self) -> &Invocation {
    &self.invocation
  }

  /// Whether the run allows steps that run scripts
  pub fn allow_script(&self) -> bool {
    self.allow_script
  }

  /// Write a file atomically, creating its parent directories, unless it
  /// already exists and `renew` is off
  pub fn write(
    &self,
    path: &Path,
    content: &[u8],
    access: Access,
    renew: bool,
  ) -> CrylResult<()> {
    save_atomic(path, content, renew, access == Access::Public)
  }

  /// The content of the file at `path` when a step must keep it: it exists and
  /// `renew` is off. A step that derives one file from another, like a public
  /// key from a private one, derives from this instead of generating anew.
  pub fn existing(
    &self,
    path: &Path,
    renew: bool,
  ) -> CrylResult<Option<Vec<u8>>> {
    if renew {
      return Ok(None);
    }
    match std::fs::read(path) {
      Ok(content) => Ok(Some(content)),
      Err(error) if error.kind() == std::io::ErrorKind::NotFound => Ok(None),
      Err(error) => Err(error.into()),
    }
  }

  /// Write a private file and the public file derived from it so that they
  /// always belong together.
  ///
  /// Without `renew`, an existing private file is kept, and the public file is
  /// derived from it only when it is missing, so a salted hash or a signed
  /// certificate does not change on every run. Otherwise `generate` makes a new
  /// pair and both files are overwritten.
  pub fn write_pair<G, D>(
    &self,
    private: &Path,
    public: &Path,
    renew: bool,
    generate: G,
    derive: D,
  ) -> CrylResult<()>
  where
    G: FnOnce() -> CrylResult<(Vec<u8>, Vec<u8>)>,
    D: FnOnce(&[u8]) -> CrylResult<Vec<u8>>,
  {
    if let Some(kept) = self.existing(private, renew)? {
      if !public.exists() {
        self.write(public, &derive(&kept)?, Access::Public, false)?;
      }
      return Ok(());
    }

    let (private_content, public_content) = generate()?;
    self.write(private, &private_content, Access::Private, true)?;
    self.write(public, &public_content, Access::Public, true)
  }

  /// A temporary directory for tools that only write their output to files.
  /// It is removed when the returned value is dropped.
  pub fn scratch(&self) -> CrylResult<tempfile::TempDir> {
    Ok(tempfile::tempdir()?)
  }

  /// Start building a call to the tool `name`, found on `PATH`
  pub fn tool(&self, name: &str) -> Tool {
    Tool {
      name: name.to_string(),
      command: Command::new(name),
      stdin: None,
    }
  }
}

impl Tool {
  /// Add an argument
  pub fn arg<S: AsRef<std::ffi::OsStr>>(mut self, arg: S) -> Self {
    self.command.arg(arg);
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
  /// before it reads everything cannot deadlock against us. The error names
  /// only the tool and not its arguments, because arguments can carry secrets.
  pub fn run(mut self) -> CrylResult<Vec<u8>> {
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
    let output = Context::default().tool("printf").arg("hello").run()?;
    assert_eq!(output, b"hello");
    Ok(())
  }

  #[test]
  fn test_tool_feeds_stdin() -> anyhow::Result<()> {
    let output = Context::default().tool("cat").stdin("piped").run()?;
    assert_eq!(output, b"piped");
    Ok(())
  }

  #[test]
  fn test_tool_failure_names_only_the_tool() -> anyhow::Result<()> {
    let result = Context::default()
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

    let context = Context::default();
    context.write(&private, b"a", Access::Private, false)?;
    context.write(&public, b"b", Access::Public, false)?;

    let mode = |path: &Path| -> anyhow::Result<u32> {
      Ok(std::fs::metadata(path)?.permissions().mode() & 0o777)
    };
    assert_eq!(mode(&private)?, 0o600);
    assert_eq!(mode(&public)?, 0o644);
    Ok(())
  }

  #[test]
  fn test_existing_only_without_renew() -> anyhow::Result<()> {
    let temp = TempDir::new()?;
    let path = temp.path().join("file");
    let context = Context::default();

    assert_eq!(context.existing(&path, false)?, None);
    std::fs::write(&path, "old")?;
    assert_eq!(context.existing(&path, false)?, Some(b"old".to_vec()));
    assert_eq!(context.existing(&path, true)?, None);
    Ok(())
  }

  #[test]
  fn test_write_pair() -> anyhow::Result<()> {
    let temp = TempDir::new()?;
    let private = temp.path().join("private");
    let public = temp.path().join("public");
    let context = Context::default();
    let pair = |renew: bool, new: &'static str| {
      context.write_pair(
        &private,
        &public,
        renew,
        || Ok((new.as_bytes().to_vec(), format!("{new}-public").into())),
        |kept| Ok([kept, b"-derived"].concat()),
      )
    };

    pair(false, "first")?;
    assert_eq!(std::fs::read_to_string(&private)?, "first");
    assert_eq!(std::fs::read_to_string(&public)?, "first-public");

    pair(false, "second")?;
    assert_eq!(std::fs::read_to_string(&private)?, "first");
    assert_eq!(std::fs::read_to_string(&public)?, "first-public");

    std::fs::remove_file(&public)?;
    pair(false, "third")?;
    assert_eq!(std::fs::read_to_string(&private)?, "first");
    assert_eq!(std::fs::read_to_string(&public)?, "first-derived");

    pair(true, "fourth")?;
    assert_eq!(std::fs::read_to_string(&private)?, "fourth");
    assert_eq!(std::fs::read_to_string(&public)?, "fourth-public");
    Ok(())
  }

  #[test]
  fn test_write_keeps_existing_without_renew() -> anyhow::Result<()> {
    let temp = TempDir::new()?;
    let path = temp.path().join("file");
    std::fs::write(&path, "old")?;

    let context = Context::default();
    context.write(&path, b"new", Access::Private, false)?;
    assert_eq!(std::fs::read_to_string(&path)?, "old");

    context.write(&path, b"new", Access::Private, true)?;
    assert_eq!(std::fs::read_to_string(&path)?, "new");
    Ok(())
  }
}
