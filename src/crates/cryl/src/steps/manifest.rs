//! The `manifest` step: write a manifest of the working directory

use std::collections::HashMap;
use std::path::{Path, PathBuf};

use crate::common::Renewal;
use crate::common::{
  Access, CrylResult, DirectoryListing, Format, relative_inside, serialize,
};
use crate::common::{Context, Invocation};
use crate::steps::Secret;
use crate::tools;

/// Write a manifest of the working directory: the cryl and tool versions,
/// hashes of how cryl was started, and a hash of every file in the working
/// directory except the manifest itself. Run it after
/// `working-directory` to make a manifest of a subdirectory.
///
/// The manifest is made from every file there, so it is made again at the end
/// of every run, from the files as they end. It has no time in it, so it only
/// changes when what it hashes does.
#[derive(
  Debug,
  Clone,
  serde::Serialize,
  serde::Deserialize,
  schemars::JsonSchema,
  clap::Args,
)]
#[schemars(rename = "ManifestArguments")]
pub struct Arguments {
  /// Path of the manifest
  pub path: PathBuf,
  /// Format of the manifest. Without it, the extension of `path` decides.
  #[serde(default)]
  #[arg(long)]
  pub format: Option<Format>,
}

/// See [`Arguments`]
#[derive(Debug)]
pub struct Manifest {
  arguments: Arguments,
}

/// What a manifest records
#[derive(Debug, Clone, serde::Serialize, serde::Deserialize)]
pub struct Record {
  /// Version of cryl itself
  pub cryl_version: String,
  /// SHA512 of each environment variable cryl was started with
  pub environment_hashes: HashMap<String, String>,
  /// The tools found on `PATH`, by their name
  pub tools: HashMap<String, ToolRecord>,
  /// SHA512 of the canonical working directory cryl was started in
  pub working_directory_hash: String,
  /// SHA512 of the command line, space delimited
  pub cli_hash: String,
  /// SHA512 of the specification, when the run had one
  pub spec_hash: Option<String>,
  /// Format of the specification, when the run had one
  pub spec_format: Option<String>,
  /// SHA512 of each file of the working directory, by its `/` delimited path
  pub output_hashes: HashMap<String, String>,
}

/// What a manifest records about a tool
#[derive(Debug, Clone, serde::Serialize, serde::Deserialize)]
pub struct ToolRecord {
  /// Version of the package that provides it
  pub version: String,
  /// Canonical path of its binary
  pub path: String,
}

impl Secret for Manifest {
  type Schema = Arguments;
  type Command = Arguments;
  type Arguments = Arguments;

  const COMPOSITE: bool = true;

  fn new(arguments: Arguments) -> Self {
    Self { arguments }
  }

  fn secret(&self) -> PathBuf {
    self.arguments.path.clone()
  }

  fn make<C: Context>(&self, context: &C, renewal: Renewal) -> CrylResult<()> {
    let Arguments { path, format } = &self.arguments;
    let format = match format {
      Some(format) => *format,
      None => Format::detect_from_path(path)?,
    };
    let itself = own_key(path);

    let mut record = Record::new(context.invocation());
    for (binary, package) in tools::binaries() {
      if let Some(found) = context.tool_path(binary) {
        record.record_tool(binary, package.version, &found);
      }
    }
    for (listed, content) in context.list(&DirectoryListing::Deep)? {
      let key = listed.name.joined("/");
      if Some(&key) != itself.as_ref() {
        record.record_output(&key, &content);
      }
    }

    let content = serialize(&record, format)?;
    context.write(path, content.as_bytes(), Access::Public, renewal)
  }
}

impl Record {
  /// Start the record of a run started as `invocation`
  pub fn new(invocation: &Invocation) -> Self {
    let specification = invocation.specification.as_ref();
    Self {
      cryl_version: tools::cryl_version().to_string(),
      environment_hashes: invocation
        .environment
        .iter()
        .map(|(key, value)| (key.clone(), hash(value.as_bytes())))
        .collect(),
      tools: HashMap::new(),
      working_directory_hash: hash(invocation.working_directory.as_bytes()),
      cli_hash: hash(invocation.command_line.as_bytes()),
      spec_hash: specification.map(|source| hash(source.content.as_bytes())),
      spec_format: specification.map(|source| source.format.to_string()),
      output_hashes: HashMap::new(),
    }
  }

  /// Record the tool `binary` with the `version` of its package, and the
  /// canonical `path` of its binary
  pub fn record_tool(&mut self, binary: &str, version: &str, path: &Path) {
    self.tools.insert(
      binary.to_string(),
      ToolRecord {
        version: version.to_string(),
        path: path.to_string_lossy().to_string(),
      },
    );
  }

  /// Record an output file, by its `/` delimited path, and its hash
  pub fn record_output(&mut self, path: &str, content: &[u8]) {
    self.output_hashes.insert(path.to_string(), hash(content));
  }
}

/// SHA512 of `content` in hex. CNSA 2.0 asks for SHA-384 or SHA-512.
pub fn hash(content: &[u8]) -> String {
  use sha2::{Digest, Sha512};
  hex::encode(Sha512::digest(content))
}

/// The key the manifest at `path` gets in a deep listing of the working
/// directory, if it is inside it
fn own_key(path: &Path) -> Option<String> {
  let relative = relative_inside(path).ok()?;
  let parts = relative
    .components()
    .map(|part| part.as_os_str().to_string_lossy())
    .collect::<Vec<_>>();
  Some(parts.join("/"))
}

#[cfg(test)]
mod tests {
  use super::*;
  use crate::common::TempCurrentDir;
  use crate::common::{DiskContext, SpecificationSource};
  use serial_test::serial;

  fn manifest(path: &str, format: Option<Format>) -> CrylResult<()> {
    let invocation = Invocation {
      command_line: "cryl path spec.json".to_string(),
      working_directory: "/start".to_string(),
      environment: HashMap::from([("KEY".to_string(), "value".to_string())]),
      specification: Some(SpecificationSource {
        content: "{}".to_string(),
        format: Format::Json,
      }),
    };
    Manifest::new(Arguments {
      path: PathBuf::from(path),
      format,
    })
    .make(&DiskContext::new(false, invocation), Renewal::Replace)
  }

  fn read(path: &str) -> anyhow::Result<Record> {
    Ok(serde_json::from_str(&std::fs::read_to_string(path)?)?)
  }

  #[test]
  fn test_hash() {
    assert_eq!(
      hash(b"test data"),
      "0e1e21ecf105ec853d24d728867ad70613c21663a4693074b2a3619c1bd39d66b588c33723bb466c72424e80e3ca63c249078ab347bab9428500e7ee43059d0d"
    );
  }

  #[test]
  #[serial(working_directory)]
  fn test_manifest() -> anyhow::Result<()> {
    let _temp = TempCurrentDir::new()?;
    std::fs::create_dir_all("sub")?;
    std::fs::write("file.txt", "content")?;
    std::fs::write("sub/nested.txt", "nested")?;

    manifest("cryl-manifest.json", None)?;

    let written = read("cryl-manifest.json")?;
    assert_eq!(
      written.output_hashes,
      HashMap::from([
        ("file.txt".to_string(), hash(b"content")),
        ("sub/nested.txt".to_string(), hash(b"nested")),
      ])
    );
    assert_eq!(written.cli_hash, hash(b"cryl path spec.json"));
    assert_eq!(written.working_directory_hash, hash(b"/start"));
    assert_eq!(written.spec_hash, Some(hash(b"{}")));
    assert_eq!(written.spec_format.as_deref(), Some("json"));
    assert_eq!(written.environment_hashes.get("KEY"), Some(&hash(b"value")));
    assert_eq!(written.cryl_version, tools::cryl_version());
    assert!(written.tools.contains_key(tools::OPENSSL));
    Ok(())
  }

  #[test]
  fn test_record_without_specification() {
    let record = Record::new(&Invocation::default());
    assert_eq!(record.spec_hash, None);
    assert_eq!(record.spec_format, None);
  }

  #[test]
  #[serial(working_directory)]
  fn test_manifest_skips_itself_on_rerun() -> anyhow::Result<()> {
    let _temp = TempCurrentDir::new()?;
    std::fs::write("file.txt", "content")?;

    manifest("./meta/manifest.json", None)?;
    manifest("./meta/manifest.json", None)?;

    let written = read("meta/manifest.json")?;
    assert_eq!(written.output_hashes.len(), 1);
    assert!(written.output_hashes.contains_key("file.txt"));
    Ok(())
  }

  #[test]
  #[serial(working_directory)]
  fn test_manifest_format() -> anyhow::Result<()> {
    let _temp = TempCurrentDir::new()?;

    manifest("manifest.yaml", None)?;
    manifest("manifest.out", Some(Format::Toml))?;

    let yaml: Record =
      serde_yaml::from_str(&std::fs::read_to_string("manifest.yaml")?)?;
    assert!(yaml.output_hashes.is_empty());
    let toml: Record =
      toml::from_str(&std::fs::read_to_string("manifest.out")?)?;
    assert!(toml.output_hashes.contains_key("manifest.yaml"));
    assert!(manifest("manifest.out", None).is_err());
    Ok(())
  }
}
