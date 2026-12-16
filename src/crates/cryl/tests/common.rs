//! What the end-to-end tests share: a temporary workspace with a working
//! directory, specifications written into it, and the cryl binary

#![allow(dead_code, reason = "Every test crate uses only some of these")]

use std::path::{Path, PathBuf};

use assert_cmd::Command;
use tempfile::TempDir;

/// A temporary directory with a `work` directory inside, where cryl runs
pub struct Workspace {
  temp: TempDir,
  work: PathBuf,
}

impl Workspace {
  /// Make the workspace
  pub fn new() -> anyhow::Result<Self> {
    let temp = TempDir::new()?;
    let work = temp.path().join("work");
    std::fs::create_dir(&work)?;
    std::fs::create_dir(temp.path().join("tmp"))?;
    Ok(Self { temp, work })
  }

  /// A path in the workspace, next to the working directory
  pub fn outside(&self, name: &str) -> PathBuf {
    self.temp.path().join(name)
  }

  /// A path in the working directory
  pub fn work(&self, name: &str) -> PathBuf {
    self.work.join(name)
  }

  /// Write a file in the working directory, with its parents
  pub fn write(&self, name: &str, content: &str) -> anyhow::Result<()> {
    write(&self.work(name), content)
  }

  /// Read a file of the working directory
  pub fn read(&self, name: &str) -> anyhow::Result<String> {
    Ok(std::fs::read_to_string(self.work(name))?)
  }

  /// Write the steps as a JSON specification next to the working directory
  /// and return its path. The state file is next to the working directory
  /// too, and the specification names it with an absolute path, so it is the
  /// same file for the steps after a `working-directory` step.
  pub fn spec(&self, steps: serde_json::Value) -> anyhow::Result<PathBuf> {
    let mut spec = spec_json(steps);
    spec["state"] = serde_json::json!(self.outside("state.toml"));
    self.spec_text("spec.json", &spec.to_string())
  }

  /// Write a specification with the given name and text next to the working
  /// directory and return its path
  pub fn spec_text(&self, name: &str, text: &str) -> anyhow::Result<PathBuf> {
    let path = self.outside(name);
    write(&path, text)?;
    Ok(path)
  }

  /// `cryl path <spec> --nosandbox` in the working directory
  pub fn run(&self, spec: &Path) -> Command {
    let mut command = self.cryl();
    command.arg("path").arg(spec).arg("--nosandbox");
    command
  }

  /// `cryl path <spec>` in the working directory, in the sandbox
  pub fn run_sandboxed(&self, spec: &Path) -> Command {
    let mut command = self.cryl();
    command.arg("path").arg(spec);
    command
  }

  /// The cryl binary, started in the working directory, with the `tmp`
  /// directory next to it as its temporary directory, so a test can see what
  /// a run leaves in it
  pub fn cryl(&self) -> Command {
    let mut command = cryl();
    command.current_dir(&self.work).env("TMPDIR", self.tmp());
    command
  }

  /// The temporary directory of the runs of this workspace
  pub fn tmp(&self) -> PathBuf {
    self.outside("tmp")
  }
}

/// The cryl binary
pub fn cryl() -> Command {
  Command::new(cryl_path())
}

/// Path of the cryl binary under test
pub fn cryl_path() -> PathBuf {
  PathBuf::from(env!("CARGO_BIN_EXE_cryl"))
}

/// A specification with the given steps, and the state file next to the
/// working directory for the steps that make secrets
pub fn spec_json(steps: serde_json::Value) -> serde_json::Value {
  serde_json::json!({ "state": "../state.toml", "steps": steps })
}

/// Write a file, with its parents
pub fn write(path: &Path, content: &str) -> anyhow::Result<()> {
  if let Some(parent) = path.parent() {
    std::fs::create_dir_all(parent)?;
  }
  std::fs::write(path, content)?;
  Ok(())
}

/// SHA512 of `content` in hex, as the manifest has it
pub fn sha512(content: &[u8]) -> String {
  use sha2::{Digest, Sha512};
  hex::encode(Sha512::digest(content))
}
