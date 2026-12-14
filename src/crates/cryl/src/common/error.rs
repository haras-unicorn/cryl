use std::{env::VarError, fmt::Display, path::PathBuf};

use clap_stdin::StdinError;
use thiserror::Error;

/// Errors that can occur during cryl operations
#[derive(Error, Debug)]
pub enum CrylError {
  /// Reading or writing a file, or starting a process, failed
  #[error("IO error: {0}")]
  Io(#[from] std::io::Error),

  /// Reading or writing JSON failed
  #[error("JSON serialization error: {0}")]
  JsonSerialization(#[from] serde_json::Error),

  /// Reading or writing YAML failed
  #[error("YAML serialization error: {0}")]
  YamlSerialization(#[from] serde_yaml::Error),

  /// Writing TOML failed
  #[error("TOML serialization error: {0}")]
  TomlSerialization(#[from] toml::ser::Error),

  /// Reading TOML failed
  #[error("TOML deserialization error: {0}")]
  TomlDeserialization(#[from] toml::de::Error),

  /// A tool exited with an error. Only the tool is named and not its
  /// arguments, because they can carry secrets.
  #[error("Tool execution failed: {tool} exited with {exit_code}\n{stderr}")]
  ToolExecution {
    /// The tool
    tool: String,
    /// Its exit code, `-1` when it had none
    exit_code: i32,
    /// What it printed to stderr
    stderr: String,
  },

  /// Running in the sandbox failed
  #[error("Sandbox error: {0}")]
  Sandbox(String),

  /// A format name or file extension is not JSON, YAML or TOML
  #[error("Invalid format: {0}")]
  InvalidFormat(String),

  /// The arguments or the specification are not valid
  #[error("Validation failed: {0}")]
  Validation(String),

  /// Rendering a Mustache template failed
  #[error("Template error: {0}")]
  Template(#[from] mustache::Error),

  /// Never happens, for conversions that can not fail
  #[error("Infallible: {0}")]
  Infallible(#[from] std::convert::Infallible),

  /// The working directory is gone or unreadable
  #[error("No working directory")]
  WorkingDirectory,

  /// A listed file is missing
  #[error("Listing directory failed because file '{0}' not found")]
  DirectoryListing(PathBuf),

  /// Reading an argument from a file or stdin failed
  #[error("Error reading file from stdin: {0}")]
  Stdin(#[from] StdinError),

  /// More than one thing failed
  #[error("Multiple errors occurred:\n{0}")]
  Multiple(MultiCrylError),

  /// An environment variable is missing or not valid UTF-8
  #[error("Failed to get environment variable: {0}")]
  EnvVar(#[from] VarError),

  /// A tree of values does not have the shape of a directory
  #[error("In memory filesystem failure: {0}")]
  InMemoryFilesystem(String),
}

impl CrylError {
  /// One error of all of `errors`
  pub fn multiple<T: IntoIterator<Item = CrylError>>(errors: T) -> CrylError {
    CrylError::Multiple(MultiCrylError {
      errors: errors.into_iter().collect::<Vec<_>>(),
    })
  }
}

/// Errors that occurred together
#[derive(Debug)]
pub struct MultiCrylError {
  /// The errors
  pub errors: Vec<CrylError>,
}

impl Display for MultiCrylError {
  fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
    for error in self.errors.iter() {
      error.fmt(f)?;
      f.write_str("\n")?;
    }
    Ok(())
  }
}

/// Result type alias for cryl operations
pub type CrylResult<T> = std::result::Result<T, CrylError>;
