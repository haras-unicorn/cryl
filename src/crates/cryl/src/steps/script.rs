//! The `script` step: save a Nushell script and run it

use std::path::PathBuf;

use crate::common::{Access, CrylError, CrylResult};
use crate::context::Context;
use crate::state::Renewal;
use crate::steps::Step;
use crate::tools;

/// Save a Nushell script and run it with `nu` in the working directory. A
/// specification can only use it with `--allow-script`. Without `renew`, an
/// existing script is neither overwritten nor run again.
#[derive(
  Debug,
  Clone,
  serde::Serialize,
  serde::Deserialize,
  schemars::JsonSchema,
  clap::Args,
)]
#[schemars(rename = "ScriptArguments")]
pub struct Arguments {
  /// Path of the script, readable only by the owner
  pub name: PathBuf,
  /// The script
  pub text: String,
  /// Overwrite and run the script again if it exists
  #[serde(default)]
  #[arg(long)]
  pub renew: bool,
}

/// See [`Arguments`]
#[derive(Debug)]
pub struct Script {
  arguments: Arguments,
}

impl Step for Script {
  type Schema = Arguments;
  type Command = Arguments;
  type Arguments = Arguments;

  fn new(arguments: Arguments) -> Self {
    Self { arguments }
  }

  fn run<C: Context>(&self, context: &C) -> CrylResult<()> {
    let Arguments { name, text, renew } = &self.arguments;
    if !context.allow_script() {
      return Err(CrylError::Validation(
        "The script step is not allowed. Use --allow-script to allow it."
          .to_string(),
      ));
    }
    if context.existing(name, Renewal::from(*renew))?.is_some() {
      return Ok(());
    }
    context.write(name, text.as_bytes(), Access::Private, Renewal::Replace)?;
    context.tool(tools::NU).arg(name).run()?;
    Ok(())
  }

  fn exports(&self) -> bool {
    false
  }
}

#[cfg(test)]
mod tests {
  use super::*;
  use crate::context::{DiskContext, Invocation};
  use std::os::unix::fs::PermissionsExt;
  use std::path::Path;
  use tempfile::TempDir;

  fn script(name: &Path, text: &str, renew: bool) -> CrylResult<()> {
    Script::new(Arguments {
      name: name.to_path_buf(),
      text: text.to_string(),
      renew,
    })
    .run(&DiskContext::new(true, Invocation::default()))
  }

  fn saving(output: &Path, text: &str) -> String {
    format!("\"{text}\" | save --force {output:?}")
  }

  #[test]
  fn test_script_saves_and_runs() -> anyhow::Result<()> {
    let temp = TempDir::new()?;
    let path = temp.path().join("subdir").join("script.nu");
    let output = temp.path().join("output.txt");
    let text = format!(
      "let name = \"Alice\"\n$\"Hello, ($name)! ✓\" | save --force {output:?}"
    );

    script(&path, &text, false)?;

    assert_eq!(std::fs::read_to_string(&path)?, text);
    assert_eq!(std::fs::read_to_string(&output)?, "Hello, Alice! ✓");
    let mode = std::fs::metadata(&path)?.permissions().mode() & 0o777;
    assert_eq!(mode, 0o600);
    Ok(())
  }

  #[test]
  fn test_script_renew() -> anyhow::Result<()> {
    let temp = TempDir::new()?;
    let path = temp.path().join("script.nu");
    let output = temp.path().join("output.txt");
    std::fs::write(&path, "existing")?;

    script(&path, &saving(&output, "ran"), false)?;
    assert_eq!(std::fs::read_to_string(&path)?, "existing");
    assert!(!output.exists());

    script(&path, &saving(&output, "ran"), true)?;
    assert_eq!(std::fs::read_to_string(&output)?, "ran");
    Ok(())
  }

  #[test]
  fn test_script_failure() -> anyhow::Result<()> {
    let temp = TempDir::new()?;
    let result = script(&temp.path().join("script.nu"), "exit 3", false);
    assert!(matches!(
      result,
      Err(CrylError::ToolExecution { exit_code: 3, .. })
    ));
    Ok(())
  }

  #[test]
  fn test_script_needs_permission() -> anyhow::Result<()> {
    let temp = TempDir::new()?;
    let path = temp.path().join("script.nu");

    let result = Script::new(Arguments {
      name: path.clone(),
      text: String::new(),
      renew: false,
    })
    .run(&DiskContext::default());

    assert!(matches!(result, Err(CrylError::Validation(_))));
    assert!(!path.exists());
    Ok(())
  }
}
