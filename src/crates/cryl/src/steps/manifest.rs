//! The `manifest` step: write a manifest of the working directory

use std::path::{Path, PathBuf};

use crate::common::Access;
use crate::common::{
  CrylResult, DirectoryListing, Format, list_files, relative_inside, serialize,
};
use crate::context::Context;
use crate::manifest::Manifest;
use crate::steps::Step;
use crate::versions::tool_names;

/// Write a manifest of the working directory: the cryl and tool versions,
/// hashes of how cryl was started, and a hash of every file in the working
/// directory except the manifest itself. Run it after
/// `working-directory` to make a manifest of a subdirectory.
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
pub struct ManifestStep {
  arguments: Arguments,
}

impl Step for ManifestStep {
  type Schema = Arguments;
  type Command = Arguments;
  type Arguments = Arguments;

  fn new(arguments: Arguments) -> Self {
    Self { arguments }
  }

  fn run<C: Context>(&self, context: &C) -> CrylResult<()> {
    let Arguments { path, format } = &self.arguments;
    let format = match format {
      Some(format) => *format,
      None => Format::detect_from_path(path)?,
    };
    let itself = own_key(path);

    let mut manifest = Manifest::new(context.invocation());
    for tool in tool_names() {
      manifest.record_tool(tool);
    }
    let files =
      list_files(Path::new("."), &DirectoryListing::Deep, false, "/")?;
    for (key, content) in files {
      if Some(&key) != itself.as_ref() {
        manifest.record_output(&key, &content);
      }
    }

    let content = serialize(&manifest, format)?;
    context.write(path, content.as_bytes(), Access::Public, true)
  }

  fn exports(&self) -> bool {
    false
  }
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
  use crate::context::DiskContext;
  use crate::context::{Invocation, SpecificationSource};
  use serial_test::serial;
  use std::collections::HashMap;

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
    ManifestStep::new(Arguments {
      path: PathBuf::from(path),
      format,
    })
    .run(&DiskContext::new(false, invocation))
  }

  fn read(path: &str) -> anyhow::Result<Manifest> {
    Ok(serde_json::from_str(&std::fs::read_to_string(path)?)?)
  }

  #[test]
  #[serial(working_directory)]
  fn test_manifest_hashes_working_directory() -> anyhow::Result<()> {
    let _temp = TempCurrentDir::new()?;
    std::fs::create_dir_all("sub")?;
    std::fs::write("file.txt", "content")?;
    std::fs::write("sub/nested.txt", "nested")?;

    manifest("cryl-manifest.json", None)?;

    let written = read("cryl-manifest.json")?;
    assert_eq!(written.output_hashes.len(), 2);
    assert_eq!(
      written.output_hashes.get("file.txt"),
      Some(&Manifest::compute_hash(b"content"))
    );
    assert_eq!(
      written.output_hashes.get("sub/nested.txt"),
      Some(&Manifest::compute_hash(b"nested"))
    );
    assert_eq!(
      written.cli_hash,
      Manifest::compute_hash(b"cryl path spec.json")
    );
    assert_eq!(written.spec_hash, Some(Manifest::compute_hash(b"{}")));
    assert_eq!(
      written.environment_hashes.get("KEY"),
      Some(&Manifest::compute_hash(b"value"))
    );
    Ok(())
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

    let yaml: Manifest =
      serde_yaml::from_str(&std::fs::read_to_string("manifest.yaml")?)?;
    assert!(yaml.output_hashes.is_empty());
    let toml: Manifest =
      toml::from_str(&std::fs::read_to_string("manifest.out")?)?;
    assert!(toml.output_hashes.contains_key("manifest.yaml"));
    assert!(manifest("manifest.out", None).is_err());
    Ok(())
  }
}
