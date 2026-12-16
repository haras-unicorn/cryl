//! The `text` step: write a file with the given content

use std::path::PathBuf;

use crate::common::Access;
use crate::common::CrylResult;
use crate::context::Context;
use crate::state::Renewal;
use crate::steps::Secret;

/// Write a text file with the given content
#[derive(
  Debug,
  Clone,
  serde::Serialize,
  serde::Deserialize,
  schemars::JsonSchema,
  clap::Args,
)]
#[schemars(rename = "TextArguments")]
pub struct Arguments {
  /// Path of the file to write
  pub name: PathBuf,
  /// Content to write
  pub text: String,
}

/// See [`Arguments`]
#[derive(Debug)]
pub struct Text {
  arguments: Arguments,
}

impl Secret for Text {
  type Schema = Arguments;
  type Command = Arguments;
  type Arguments = Arguments;

  fn new(arguments: Arguments) -> Self {
    Self { arguments }
  }

  fn secret(&self) -> PathBuf {
    self.arguments.name.clone()
  }

  fn make<C: Context>(&self, context: &C, renewal: Renewal) -> CrylResult<()> {
    context.write(
      &self.arguments.name,
      self.arguments.text.as_bytes(),
      Access::Private,
      renewal,
    )
  }
}

#[cfg(test)]
mod tests {
  use super::*;
  use crate::context::DiskContext;
  use std::fs;
  use std::path::Path;
  use tempfile::TempDir;

  fn text(name: &Path, text: &str, renewal: Renewal) -> CrylResult<()> {
    Text::new(Arguments {
      name: name.to_path_buf(),
      text: text.to_string(),
    })
    .make(&DiskContext::default(), renewal)
  }

  #[test]
  fn test_text_creates_file() -> anyhow::Result<()> {
    let temp = TempDir::new()?;
    let path = temp.path().join("test_text.txt");

    text(&path, "Hello, World!", Renewal::Keep)?;

    assert_eq!(fs::read_to_string(&path)?, "Hello, World!");
    Ok(())
  }

  #[test]
  fn test_text_empty_content() -> anyhow::Result<()> {
    let temp = TempDir::new()?;
    let path = temp.path().join("empty.txt");

    text(&path, "", Renewal::Keep)?;

    assert_eq!(fs::read_to_string(&path)?, "");
    Ok(())
  }

  #[test]
  fn test_text_multiline_content() -> anyhow::Result<()> {
    let temp = TempDir::new()?;
    let path = temp.path().join("multiline.txt");
    let content = "Line 1\nLine 2\nLine 3";

    text(&path, content, Renewal::Keep)?;

    assert_eq!(fs::read_to_string(&path)?, content);
    Ok(())
  }

  #[test]
  fn test_text_kept_is_not_overwritten() -> anyhow::Result<()> {
    let temp = TempDir::new()?;
    let path = temp.path().join("test_text.txt");
    fs::write(&path, "Original content")?;

    text(&path, "New content", Renewal::Keep)?;

    assert_eq!(fs::read_to_string(&path)?, "Original content");
    Ok(())
  }

  #[test]
  fn test_text_replaced_is_overwritten() -> anyhow::Result<()> {
    let temp = TempDir::new()?;
    let path = temp.path().join("test_text.txt");
    fs::write(&path, "Original content")?;

    text(&path, "New content", Renewal::Replace)?;

    assert_eq!(fs::read_to_string(&path)?, "New content");
    Ok(())
  }

  #[test]
  fn test_text_private_permissions() -> anyhow::Result<()> {
    use std::os::unix::fs::PermissionsExt;

    let temp = TempDir::new()?;
    let path = temp.path().join("test_text.txt");

    text(&path, "Secret content", Renewal::Keep)?;

    let mode = fs::metadata(&path)?.permissions().mode();
    assert_eq!(mode & 0o777, 0o600);
    Ok(())
  }

  #[test]
  fn test_text_unicode_content() -> anyhow::Result<()> {
    let temp = TempDir::new()?;
    let path = temp.path().join("unicode.txt");
    // cspell:disable-next-line
    let content = "Hello 世界! 🌍 émojis";

    text(&path, content, Renewal::Keep)?;

    assert_eq!(fs::read_to_string(&path)?, content);
    Ok(())
  }

  #[test]
  fn test_text_subdir() -> anyhow::Result<()> {
    let temp = TempDir::new()?;
    let path = temp.path().join("subdir").join("test_text.txt");

    text(&path, "Hello, World!", Renewal::Keep)?;

    assert_eq!(fs::read_to_string(&path)?, "Hello, World!");
    Ok(())
  }
}
