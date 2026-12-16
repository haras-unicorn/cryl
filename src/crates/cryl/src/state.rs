//! What cryl remembers between runs to know which files to make again: a
//! version for every file, when it expires, whether it leaked, and the
//! versions of the files it was made from. The state is a plain file in any
//! of the formats, so it is imported and exported like every other file.
//!
//! Versions are numbers and never hashes of the secrets, so the state tells
//! nothing about them. How the state and the secrets stay in sync is up to the
//! user: files without an entry are made anew, and an entry for a file that
//! is gone makes nothing.

use std::collections::BTreeMap;
use std::time::Duration;

use chrono::{DateTime, Utc};
use serde::{Deserialize, Serialize};

use crate::common::{CrylError, CrylResult, Format, deserialize, serialize};

/// How a file is to be made again
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Renewal {
  /// The file stays as it is
  Keep,
  /// The file is made again from what it is made from: a key stays, and what
  /// is made with it, like a certificate, is made again
  Reissue,
  /// The file is made again from nothing, so a key is a new key
  Replace,
}

impl Renewal {
  /// Whether a file that exists is written over
  pub fn overwrites(self) -> bool {
    self != Self::Keep
  }

  /// Whether a key that exists is thrown away
  pub fn replaces(self) -> bool {
    self == Self::Replace
  }
}

/// The `renew` flag of a step, until the state takes its place: a file is
/// either kept or replaced
impl From<bool> for Renewal {
  fn from(renew: bool) -> Self {
    if renew { Self::Replace } else { Self::Keep }
  }
}

/// The files cryl keeps track of, by their path as the specification names
/// it
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct State {
  #[serde(default)]
  files: BTreeMap<String, Entry>,
}

/// What the state knows of one file
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Entry {
  /// Counts the times the file was made, starting with 1
  pub version: u64,
  /// When the file is to be made again, if ever
  #[serde(default, skip_serializing_if = "Option::is_none")]
  pub expires: Option<DateTime<Utc>>,
  /// Whether the file leaked, so that the next run replaces it
  #[serde(default, skip_serializing_if = "std::ops::Not::not")]
  pub leaked: bool,
  /// The versions of the files it was made from, when it was made
  #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
  pub inputs: BTreeMap<String, u64>,
}

impl State {
  /// Read the state from `content`. Nothing in it is an empty state.
  pub fn parse(content: &str, format: Format) -> CrylResult<Self> {
    if content.trim().is_empty() {
      return Ok(Self::default());
    }
    deserialize(content, format)
  }

  /// Write the state in `format`
  pub fn render(&self, format: Format) -> CrylResult<String> {
    serialize(self, format)
  }

  /// The entry of the file at `path`
  pub fn entry(&self, path: &str) -> Option<&Entry> {
    self.files.get(path)
  }

  /// How to make the file at `path` at `now`: a file that is not in the state
  /// or that leaked is replaced, and one that expired or was made from files
  /// that have changed since is made again from them. Files that were made
  /// from a file that changed keep their own keys, because it is that file
  /// that is no longer good and not theirs.
  pub fn renewal(&self, path: &str, now: DateTime<Utc>) -> Renewal {
    let Some(entry) = self.entry(path) else {
      return Renewal::Replace;
    };
    if entry.leaked {
      return Renewal::Replace;
    }
    let changed = entry.inputs.iter().any(|(input, version)| {
      self.entry(input).map(|input| input.version) != Some(*version)
    });
    let expired = entry.expires.is_some_and(|expires| expires <= now);
    if changed || expired {
      Renewal::Reissue
    } else {
      Renewal::Keep
    }
  }

  /// Remember that the file at `path` was made at `now`, from the files
  /// `inputs`, and expires after `lifetime`. Its version goes up, it is no
  /// longer leaked, and the versions of the inputs the state knows are
  /// written down.
  pub fn record(
    &mut self,
    path: &str,
    inputs: &[&str],
    lifetime: Option<Duration>,
    now: DateTime<Utc>,
  ) -> CrylResult<()> {
    let expires = lifetime.map(|lifetime| expiry(now, lifetime)).transpose()?;
    let inputs = inputs
      .iter()
      .filter_map(|input| {
        let version = self.entry(input)?.version;
        Some((input.to_string(), version))
      })
      .collect();
    let version = self
      .entry(path)
      .map_or(1, |entry| entry.version.saturating_add(1));
    self.files.insert(
      path.to_string(),
      Entry {
        version,
        expires,
        leaked: false,
        inputs,
      },
    );
    Ok(())
  }

  /// Mark the file at `path` as leaked, so that the next run replaces it
  pub fn leak(&mut self, path: &str) -> CrylResult<()> {
    match self.files.get_mut(path) {
      Some(entry) => {
        entry.leaked = true;
        Ok(())
      }
      None => Err(CrylError::Validation(format!(
        "{path} is not in the state, so it can not be marked as leaked"
      ))),
    }
  }
}

fn expiry(now: DateTime<Utc>, lifetime: Duration) -> CrylResult<DateTime<Utc>> {
  chrono::Duration::from_std(lifetime)
    .ok()
    .and_then(|lifetime| now.checked_add_signed(lifetime))
    .ok_or_else(|| {
      CrylError::Validation(format!("The lifetime {lifetime:?} is too long"))
    })
}

#[cfg(test)]
mod tests {
  use super::*;
  use chrono::TimeZone;

  const DAY: Duration = Duration::from_secs(24 * 60 * 60);

  fn start() -> DateTime<Utc> {
    Utc.with_ymd_and_hms(2026, 1, 1, 0, 0, 0).unwrap()
  }

  fn later(days: i64) -> DateTime<Utc> {
    start() + chrono::Duration::days(days)
  }

  #[test]
  fn test_a_file_that_is_not_in_the_state_is_replaced() {
    assert_eq!(State::default().renewal("key", start()), Renewal::Replace);
  }

  #[test]
  fn test_a_fresh_file_is_kept() -> anyhow::Result<()> {
    let mut state = State::default();
    state.record("key", &[], None, start())?;
    assert_eq!(state.renewal("key", later(10_000)), Renewal::Keep);
    Ok(())
  }

  #[test]
  fn test_an_expired_file_is_made_again_from_what_it_is_made_from()
  -> anyhow::Result<()> {
    let mut state = State::default();
    state.record("cert", &[], Some(DAY), start())?;
    assert_eq!(state.renewal("cert", later(0)), Renewal::Keep);
    assert_eq!(
      state.renewal("cert", start() + chrono::Duration::hours(23)),
      Renewal::Keep
    );
    assert_eq!(state.renewal("cert", later(1)), Renewal::Reissue);
    assert_eq!(state.renewal("cert", later(2)), Renewal::Reissue);
    Ok(())
  }

  #[test]
  fn test_a_leaked_file_is_replaced_until_it_is_made_again()
  -> anyhow::Result<()> {
    let mut state = State::default();
    state.record("key", &[], Some(DAY), start())?;
    state.leak("key")?;
    assert_eq!(state.renewal("key", start()), Renewal::Replace);

    state.record("key", &[], Some(DAY), start())?;
    assert_eq!(state.renewal("key", start()), Renewal::Keep);
    Ok(())
  }

  #[test]
  fn test_leaking_a_file_that_is_not_in_the_state_fails() {
    assert!(matches!(
      State::default().leak("key"),
      Err(CrylError::Validation(_))
    ));
  }

  #[test]
  fn test_recording_counts_versions() -> anyhow::Result<()> {
    let mut state = State::default();
    state.record("key", &[], None, start())?;
    assert_eq!(state.entry("key").map(|entry| entry.version), Some(1));
    state.record("key", &[], None, later(1))?;
    state.record("key", &[], None, later(2))?;
    assert_eq!(state.entry("key").map(|entry| entry.version), Some(3));
    Ok(())
  }

  #[test]
  fn test_files_follow_the_files_they_are_made_from() -> anyhow::Result<()> {
    let mut state = State::default();
    state.record("root", &[], None, start())?;
    state.record("inter", &["root"], None, start())?;
    state.record("leaf", &["inter"], None, start())?;
    assert_eq!(state.renewal("inter", start()), Renewal::Keep);
    assert_eq!(state.renewal("leaf", start()), Renewal::Keep);

    state.record("root", &[], None, later(1))?;
    assert_eq!(state.renewal("inter", later(1)), Renewal::Reissue);
    assert_eq!(state.renewal("leaf", later(1)), Renewal::Keep);

    state.record("inter", &["root"], None, later(1))?;
    assert_eq!(state.renewal("inter", later(1)), Renewal::Keep);
    assert_eq!(state.renewal("leaf", later(1)), Renewal::Reissue);

    state.record("leaf", &["inter"], None, later(1))?;
    assert_eq!(state.renewal("leaf", later(1)), Renewal::Keep);
    Ok(())
  }

  #[test]
  fn test_a_leaked_file_makes_the_files_made_from_it_reissued()
  -> anyhow::Result<()> {
    let mut state = State::default();
    state.record("ca", &[], None, start())?;
    state.record("leaf", &["ca"], None, start())?;
    state.leak("ca")?;
    assert_eq!(state.renewal("ca", start()), Renewal::Replace);
    assert_eq!(state.renewal("leaf", start()), Renewal::Keep);

    state.record("ca", &[], None, later(1))?;
    assert_eq!(state.renewal("leaf", later(1)), Renewal::Reissue);
    Ok(())
  }

  #[test]
  fn test_only_inputs_in_the_state_are_written_down() -> anyhow::Result<()> {
    let mut state = State::default();
    state.record("key", &[], None, start())?;
    state.record("file", &["key", "imported"], None, start())?;
    let inputs = state.entry("file").map(|entry| entry.inputs.clone());
    assert_eq!(inputs, Some(BTreeMap::from([("key".to_string(), 1)])));

    state.record("imported", &[], None, later(1))?;
    assert_eq!(state.renewal("file", later(1)), Renewal::Keep);
    Ok(())
  }

  #[test]
  fn test_a_lifetime_that_is_too_long_is_refused() {
    let result =
      State::default().record("key", &[], Some(Duration::MAX), start());
    assert!(matches!(result, Err(CrylError::Validation(_))));
  }

  #[test]
  fn test_the_state_is_the_same_in_every_format() -> anyhow::Result<()> {
    let mut state = State::default();
    state.record("private/ca.key", &[], Some(DAY), start())?;
    state.record("public/ca.crt", &["private/ca.key"], Some(DAY), start())?;
    state.record("other", &[], None, start())?;
    state.leak("other")?;

    for format in [Format::Json, Format::Yaml, Format::Toml] {
      let text = state.render(format)?;
      assert_eq!(State::parse(&text, format)?, state, "{format}: {text}");
    }
    Ok(())
  }

  #[test]
  fn test_an_empty_file_is_an_empty_state() -> anyhow::Result<()> {
    for format in [Format::Json, Format::Yaml, Format::Toml] {
      assert_eq!(State::parse("", format)?, State::default());
      assert_eq!(State::parse("\n", format)?, State::default());
    }
    Ok(())
  }

  #[test]
  fn test_a_state_file_written_by_hand() -> anyhow::Result<()> {
    let state = State::parse(
      "[files.\"a/b\"]\nversion = 4\nleaked = true\n",
      Format::Toml,
    )?;
    let entry = state.entry("a/b");
    assert_eq!(entry.map(|entry| entry.version), Some(4));
    assert_eq!(state.renewal("a/b", start()), Renewal::Replace);
    Ok(())
  }
}
