//! The `openbao` step: copy listed files between the working directory and
//! an OpenBao KV path

use std::path::Path;

use clap_stdin::FileOrStdin;

use crate::common::Context;
use crate::common::Renewal;
use crate::common::{Access, Direction};
use crate::common::{
  CrylError, CrylResult, DirectoryListing, Format, Node, deserialize,
};
use crate::steps::Step;
use crate::tools;

/// Copy listed files between the working directory and an OpenBao KV path,
/// overwriting what is on the side they go to.
///
/// Subdirectories become KV paths under `path`, and files become keys of the
/// secret at their directory. Files are read and written with `medusa`, and
/// on import the secret at `path` itself is read with `bao kv get`, because
/// `medusa` only reads secrets below it; the listing is read from both
/// together. Both find OpenBao through `VAULT_ADDR` and `VAULT_TOKEN`.
#[derive(
  Debug, Clone, serde::Serialize, serde::Deserialize, schemars::JsonSchema,
)]
#[schemars(rename = "OpenbaoArguments")]
pub struct Arguments {
  /// Whether files come into the working directory or go out of it
  pub direction: Direction,
  /// The KV path, for example `kv/my-app`
  pub path: String,
  /// Files to copy, read deeply on the side they come from
  pub listing: DirectoryListing,
  /// Succeed without copying when the path or a listed file is missing
  #[serde(default)]
  pub allow_fail: bool,
}

/// Copy listed files between the working directory and an OpenBao KV path,
/// overwriting what is on the side they go to. The listing is read from a
/// file or stdin.
#[derive(Debug, Clone, clap::Args)]
pub struct Command {
  /// Whether files come into the working directory or go out of it
  pub direction: Direction,
  /// The KV path, for example `kv/my-app`
  pub path: String,
  /// Format of the listing
  pub format: Format,
  /// Listing of the files to copy, `-` for stdin
  pub listing: FileOrStdin,
  /// Succeed without copying when the path or a listed file is missing
  #[arg(long)]
  pub allow_fail: bool,
}

impl TryFrom<Command> for Arguments {
  type Error = CrylError;

  fn try_from(command: Command) -> CrylResult<Self> {
    Ok(Self {
      direction: command.direction,
      path: command.path,
      listing: deserialize(&command.listing.contents()?, command.format)?,
      allow_fail: command.allow_fail,
    })
  }
}

/// See [`Arguments`]
#[derive(Debug)]
pub struct Openbao {
  arguments: Arguments,
}

impl Step for Openbao {
  type Schema = Arguments;
  type Command = Command;
  type Arguments = Arguments;

  fn new(arguments: Arguments) -> Self {
    Self { arguments }
  }

  fn run<C: Context>(&self, context: &C) -> CrylResult<()> {
    match self.arguments.direction {
      Direction::Import => self.import(context),
      Direction::Export => self.export(context),
    }
  }

  fn exports(&self) -> bool {
    self.arguments.direction == Direction::Export
  }
}

impl Openbao {
  fn import<C: Context>(&self, context: &C) -> CrylResult<()> {
    let Arguments {
      listing,
      allow_fail,
      ..
    } = &self.arguments;
    let path = self.trimmed_path()?;
    let Some(name) = path.rsplit('/').next() else {
      return Err(self.empty_path());
    };

    let below = context
      .tool(tools::MEDUSA)
      .arg("export")
      .arg(path)
      .run()
      .and_then(|output| yaml_at(&output, &[name]));
    let at = context
      .tool(tools::BAO)
      .arg("kv")
      .arg("get")
      .arg("-format=yaml")
      .arg(path)
      .run()
      .and_then(|output| yaml_at(&output, &["data", "data"]));

    let mut secrets = serde_yaml::Mapping::new();
    match (below, at) {
      (Err(below), Err(at)) => {
        if *allow_fail {
          return Ok(());
        }
        return Err(CrylError::multiple([below, at]));
      }
      (below, at) => {
        for found in [below, at].into_iter().flatten() {
          if let serde_yaml::Value::Mapping(found) = found {
            secrets.extend(found);
          }
        }
      }
    }

    let secrets: Node =
      serde_yaml::from_value(serde_yaml::Value::Mapping(secrets))?;
    for (listed, content) in secrets.list(listing, *allow_fail)? {
      context.write(
        &listed.name.to_path()?,
        &content,
        Access::Private,
        Renewal::Replace,
      )?;
    }
    Ok(())
  }

  fn export<C: Context>(&self, context: &C) -> CrylResult<()> {
    let Arguments {
      listing,
      allow_fail,
      ..
    } = &self.arguments;
    let path = self.trimmed_path()?;

    let files = context.list_in(Path::new("."), listing, *allow_fail)?;
    if files.is_empty() {
      return Ok(());
    }

    let mut secrets = Node::directory();
    for (listed, content) in files {
      let content = String::from_utf8_lossy(&content).to_string();
      secrets.insert(&listed.name.to_path()?, content)?;
    }
    context
      .tool(tools::MEDUSA)
      .arg("import")
      .arg(path)
      .arg("-")
      .stdin(serde_yaml::to_string(&secrets)?)
      .run()?;
    Ok(())
  }

  fn trimmed_path(&self) -> CrylResult<&str> {
    let path = self.arguments.path.trim_end_matches('/');
    if path.is_empty() {
      return Err(self.empty_path());
    }
    Ok(path)
  }

  fn empty_path(&self) -> CrylError {
    CrylError::Validation("The OpenBao path is empty".to_string())
  }
}

fn yaml_at(output: &[u8], keys: &[&str]) -> CrylResult<serde_yaml::Value> {
  let parsed: serde_yaml::Value = serde_yaml::from_slice(output)?;
  keys
    .iter()
    .try_fold(&parsed, |value, key| value.get(*key))
    .cloned()
    .ok_or_else(|| {
      CrylError::Validation(format!(
        "OpenBao output has nothing at {}",
        keys.join(".")
      ))
    })
}

#[cfg(test)]
mod tests {
  use super::*;
  use crate::common::DiskContext;
  use crate::common::{TempCurrentDir, openbao_container};
  use serial_test::serial;
  use std::path::PathBuf;
  use std::process::Command as Process;

  fn openbao(
    direction: Direction,
    path: &str,
    listing: DirectoryListing,
    allow_fail: bool,
  ) -> CrylResult<()> {
    Openbao::new(Arguments {
      direction,
      path: path.to_string(),
      listing,
      allow_fail,
    })
    .run(&DiskContext::default())
  }

  fn same_names(names: &[&str]) -> DirectoryListing {
    DirectoryListing::Map(
      names
        .iter()
        .map(|name| (name.to_string(), PathBuf::from(name)))
        .collect(),
    )
  }

  fn put(path: &str, entries: &[String]) -> anyhow::Result<()> {
    Process::new("bao")
      .args(["kv", "put", path])
      .args(entries)
      .output()?;
    Ok(())
  }

  fn get(path: &str) -> anyhow::Result<serde_json::Value> {
    let output = Process::new("bao")
      .args(["kv", "get", "-format=json", path])
      .output()?;
    if !output.status.success() {
      anyhow::bail!(
        "bao kv get failed: {}",
        String::from_utf8_lossy(&output.stderr)
      );
    }
    Ok(serde_json::from_slice(&output.stdout)?)
  }

  #[tokio::test]
  #[serial(environment)]
  #[serial(working_directory)]
  async fn test_openbao_import() -> anyhow::Result<()> {
    let _container = openbao_container("openbao-import-test").await?;
    put(
      "kv/my-app",
      &[
        "secret.txt=top-secret".to_string(),
        "config.yaml=port: 8080".to_string(),
      ],
    )?;

    let _temp = TempCurrentDir::new()?;
    let listing = same_names(&["secret.txt", "config.yaml"]);
    openbao(Direction::Import, "kv/my-app", listing, false)?;

    assert_eq!(std::fs::read_to_string("secret.txt")?, "top-secret");
    assert_eq!(std::fs::read_to_string("config.yaml")?, "port: 8080");
    Ok(())
  }

  #[tokio::test]
  #[serial(environment)]
  #[serial(working_directory)]
  async fn test_openbao_import_mixed_depth() -> anyhow::Result<()> {
    let _container = openbao_container("openbao-mixed-test").await?;
    put(
      "kv/my-app",
      &[
        "config.yaml=port: 8080".to_string(),
        "secrets/api-key.txt=abc123".to_string(),
      ],
    )?;

    let _temp = TempCurrentDir::new()?;
    let listing = same_names(&["config.yaml", "secrets/api-key.txt"]);
    openbao(Direction::Import, "kv/my-app", listing, false)?;

    assert_eq!(std::fs::read_to_string("config.yaml")?, "port: 8080");
    assert_eq!(std::fs::read_to_string("secrets/api-key.txt")?, "abc123");
    Ok(())
  }

  #[tokio::test]
  #[serial(environment)]
  #[serial(working_directory)]
  async fn test_openbao_import_deep_nesting() -> anyhow::Result<()> {
    let _container = openbao_container("openbao-nested-test").await?;
    let file = "config/production/database/connection.yaml";
    let content = "host: localhost\nport: 5432";
    put("kv/my-app", &[format!("{file}={content}")])?;

    let _temp = TempCurrentDir::new()?;
    openbao(Direction::Import, "kv/my-app", same_names(&[file]), false)?;

    assert_eq!(std::fs::read_to_string(file)?, content);
    assert!(!Path::new("connection.yaml").exists());
    Ok(())
  }

  #[tokio::test]
  #[serial(environment)]
  #[serial(working_directory)]
  async fn test_openbao_import_missing_path_allow_fail() -> anyhow::Result<()> {
    let _container = openbao_container("openbao-missing-test").await?;
    let _temp = TempCurrentDir::new()?;

    let listing = DirectoryListing::Map(Default::default());
    openbao(Direction::Import, "kv/nonexistent", listing.clone(), true)?;

    let result = openbao(Direction::Import, "kv/nonexistent", listing, false);
    assert!(result.is_err());
    Ok(())
  }

  #[tokio::test]
  #[serial(environment)]
  #[serial(working_directory)]
  async fn test_openbao_export() -> anyhow::Result<()> {
    let _container = openbao_container("openbao-export-test").await?;
    let _temp = TempCurrentDir::new()?;
    std::fs::write("secret.txt", "top-secret")?;
    std::fs::write("config.yaml", "port: 8080")?;

    openbao(
      Direction::Export,
      "kv/my-app",
      DirectoryListing::Flat,
      false,
    )?;

    let json = get("kv/my-app")?;
    assert_eq!(json["data"]["data"]["secret.txt"], "top-secret");
    assert_eq!(json["data"]["data"]["config.yaml"], "port: 8080");
    Ok(())
  }

  #[tokio::test]
  #[serial(environment)]
  #[serial(working_directory)]
  async fn test_openbao_export_empty_directory() -> anyhow::Result<()> {
    let _container = openbao_container("openbao-export-empty-test").await?;
    let _temp = TempCurrentDir::new()?;

    openbao(
      Direction::Export,
      "kv/empty-app",
      DirectoryListing::Flat,
      false,
    )?;
    Ok(())
  }

  #[tokio::test]
  #[serial(environment)]
  #[serial(working_directory)]
  async fn test_openbao_export_with_trailing_slash() -> anyhow::Result<()> {
    let _container = openbao_container("openbao-export-slash-test").await?;
    let _temp = TempCurrentDir::new()?;
    std::fs::write("data.txt", "test-data")?;

    openbao(
      Direction::Export,
      "kv/slash-app/",
      DirectoryListing::Flat,
      false,
    )?;

    let json = get("kv/slash-app")?;
    assert_eq!(json["data"]["data"]["data.txt"], "test-data");
    Ok(())
  }

  #[tokio::test]
  #[serial(environment)]
  #[serial(working_directory)]
  async fn test_openbao_export_subdir() -> anyhow::Result<()> {
    let _container = openbao_container("openbao-export-subdir-test").await?;
    let _temp = TempCurrentDir::new()?;
    std::fs::create_dir_all("subdir")?;
    std::fs::write("subdir/secret.txt", "top-secret")?;
    std::fs::write("subdir/config.yaml", "port: 8080")?;

    openbao(
      Direction::Export,
      "kv/my-app",
      DirectoryListing::Deep,
      false,
    )?;

    let output = Process::new("medusa").args(["export", "kv"]).output()?;
    if !output.status.success() {
      anyhow::bail!(
        "medusa export failed: {}",
        String::from_utf8_lossy(&output.stderr)
      );
    }
    let yaml: serde_json::Value = serde_yaml::from_slice(&output.stdout)?;
    assert_eq!(yaml["my-app"]["subdir"]["secret.txt"], "top-secret");
    assert_eq!(yaml["my-app"]["subdir"]["config.yaml"], "port: 8080");
    Ok(())
  }

  #[test]
  fn test_openbao_exports_only_on_export() {
    let step = |direction| {
      Openbao::new(Arguments {
        direction,
        path: "kv/app".to_string(),
        listing: DirectoryListing::Flat,
        allow_fail: false,
      })
    };
    assert!(!step(Direction::Import).exports());
    assert!(step(Direction::Export).exports());
  }
}
