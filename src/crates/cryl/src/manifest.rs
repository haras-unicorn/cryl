//! The manifest the `manifest` step writes: what made the files in a
//! directory, and hashes of them

use crate::context::Invocation;
use crate::versions::{cryl_version, tool_version};
use std::collections::HashMap;

/// Information about a tool used during execution
#[derive(Debug, Clone, serde::Serialize, serde::Deserialize)]
pub struct ToolInfo {
  /// Version of the tool
  pub version: String,
  /// Canonicalized path to the tool binary
  pub path: String,
}

/// Manifest containing execution metadata and output hashes
#[derive(Debug, Clone, serde::Serialize, serde::Deserialize)]
pub struct Manifest {
  /// Version of cryl itself
  pub cryl_version: String,
  /// Timestamp of when the manifest was created (ISO 8601 format)
  pub timestamp: String,
  /// Map of environment variables to their SHA256 hashes
  pub environment_hashes: HashMap<String, String>,
  /// Map of tool names to their version information
  pub tools: HashMap<String, ToolInfo>,
  /// SHA256 of the canonical working directory cryl was started in
  pub working_directory_hash: String,
  /// SHA256 hash of the command line invocation in format `<command> ...<args>` (space-delimited)
  pub cli_hash: String,
  /// SHA256 hash of the specification, when the run had one
  pub spec_hash: Option<String>,
  /// Format of the specification (json, yaml, toml), when the run had one
  pub spec_format: Option<String>,
  /// Map of output file paths to their SHA256 hashes
  pub output_hashes: HashMap<String, String>,
}

impl Manifest {
  /// Start a manifest of a run started as `invocation`
  pub fn new(invocation: &Invocation) -> Self {
    let specification = invocation.specification.as_ref();
    Self {
      cryl_version: cryl_version().to_string(),
      timestamp: chrono::Utc::now().to_rfc3339(),
      environment_hashes: invocation
        .environment
        .iter()
        .map(|(key, value)| (key.clone(), Self::compute_hash(value.as_bytes())))
        .collect(),
      tools: HashMap::new(),
      working_directory_hash: Self::compute_hash(
        invocation.working_directory.as_bytes(),
      ),
      cli_hash: Self::compute_hash(invocation.command_line.as_bytes()),
      spec_hash: specification
        .map(|source| Self::compute_hash(source.content.as_bytes())),
      spec_format: specification.map(|source| source.format.to_string()),
      output_hashes: HashMap::new(),
    }
  }

  /// Compute SHA256 hash of content
  pub fn compute_hash(content: &[u8]) -> String {
    use sha2::{Digest, Sha256};
    let mut hasher = Sha256::new();
    hasher.update(content);
    hex::encode(hasher.finalize())
  }

  /// Record a tool that was used during execution
  pub fn record_tool(&mut self, tool: &str) {
    if let Ok(tool_path) = which::which(tool)
      && let Ok(canonical) = std::fs::canonicalize(&tool_path)
    {
      let version = tool_version(tool)
        .map(|v| v.to_string())
        .unwrap_or_else(|| "unknown".to_string());

      self.tools.insert(
        tool.to_string(),
        ToolInfo {
          version,
          path: canonical.to_string_lossy().to_string(),
        },
      );
    }
  }

  /// Record an output file, by its `/` delimited path, and its hash
  pub fn record_output(&mut self, path: &str, content: &[u8]) {
    self
      .output_hashes
      .insert(path.to_string(), Self::compute_hash(content));
  }
}

#[cfg(test)]
mod tests {
  use super::*;
  use crate::common::Format;
  use crate::context::SpecificationSource;

  #[test]
  fn test_manifest_compute_hash() {
    let hash = Manifest::compute_hash(b"test data");
    assert_eq!(hash.len(), 64);
  }

  #[test]
  fn test_manifest_new() {
    let manifest = Manifest::new(&Invocation {
      command_line: "cryl".to_string(),
      working_directory: "/work".to_string(),
      environment: HashMap::new(),
      specification: Some(SpecificationSource {
        content: "test spec".to_string(),
        format: Format::Json,
      }),
    });
    assert!(manifest.environment_hashes.is_empty());
    assert!(manifest.tools.is_empty());
    assert_eq!(manifest.cli_hash, Manifest::compute_hash(b"cryl"));
    assert_eq!(
      manifest.working_directory_hash,
      Manifest::compute_hash(b"/work")
    );
    assert!(!manifest.cryl_version.is_empty());
    assert!(!manifest.timestamp.is_empty());
    assert_eq!(
      manifest.spec_hash,
      Some(Manifest::compute_hash(b"test spec"))
    );
    assert_eq!(manifest.spec_format.as_deref(), Some("json"));
    assert!(manifest.output_hashes.is_empty());
  }

  #[test]
  fn test_manifest_without_specification() {
    let manifest = Manifest::new(&Invocation::default());
    assert_eq!(manifest.spec_hash, None);
    assert_eq!(manifest.spec_format, None);
  }

  #[test]
  fn test_manifest_record_tool() {
    let mut manifest = Manifest::new(&Invocation::default());
    manifest.record_tool("openssl");
    assert!(manifest.tools.contains_key("openssl"));
  }
}
