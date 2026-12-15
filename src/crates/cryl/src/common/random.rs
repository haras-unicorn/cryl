//! Random strings, made from the randomness of OpenSSL

use super::CrylResult;
use crate::context::Context;
use crate::tools;

/// The characters a random string is made of
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Characters {
  /// Letters of both cases and digits
  Alphanumeric,
  /// Digits only
  Digits,
}

/// A random string of `length` characters of the kind `characters`, made with
/// the OpenSSL that `context` runs. OpenSSL gives random bytes as base64, and
/// the characters that do not belong to `characters` are dropped until there
/// are enough.
pub fn random_string<C: Context + ?Sized>(
  context: &C,
  characters: Characters,
  length: usize,
) -> CrylResult<String> {
  let mut result = String::new();
  while result.len() < length {
    let missing = length.saturating_sub(result.len());
    let bytes = missing.saturating_mul(2).max(32);
    let base64 = context
      .tool(tools::OPENSSL)
      .arg("rand")
      .arg("-base64")
      .arg(bytes.to_string())
      .run()?;
    result.extend(
      String::from_utf8_lossy(&base64)
        .chars()
        .filter(|character| characters.accepts(*character))
        .take(missing),
    );
  }
  Ok(result)
}

impl Characters {
  fn accepts(self, character: char) -> bool {
    match self {
      Characters::Alphanumeric => character.is_ascii_alphanumeric(),
      Characters::Digits => character.is_ascii_digit(),
    }
  }
}

#[cfg(test)]
mod tests {
  use super::*;
  use crate::context::DiskContext;

  #[test]
  fn test_random_alphanumeric() -> anyhow::Result<()> {
    let result =
      random_string(&DiskContext::default(), Characters::Alphanumeric, 16)?;
    assert_eq!(result.len(), 16);
    assert!(result.chars().all(|c| c.is_ascii_alphanumeric()));
    Ok(())
  }

  #[test]
  fn test_random_digits() -> anyhow::Result<()> {
    let result = random_string(&DiskContext::default(), Characters::Digits, 8)?;
    assert_eq!(result.len(), 8);
    assert!(result.chars().all(|c| c.is_ascii_digit()));
    Ok(())
  }

  #[test]
  fn test_random_strings_differ() -> anyhow::Result<()> {
    let context = DiskContext::default();
    let first = random_string(&context, Characters::Alphanumeric, 32)?;
    let second = random_string(&context, Characters::Alphanumeric, 32)?;
    assert_ne!(first, second);
    Ok(())
  }
}
