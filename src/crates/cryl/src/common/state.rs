//! What cryl remembers between runs to know which files to make again: a
//! version for every file, when it expires, whether it leaked, the versions
//! of the files it was made from and the listings it read them with, and the
//! secret it is part of. The state is a plain file in any of the formats, so
//! it is imported and exported like every other file.
//!
//! Versions are numbers and never hashes of the secrets, so the state tells
//! nothing about them. How the state and the secrets stay in sync is up to the
//! user: files without an entry are made anew, and a file that is in the
//! state but gone from the disk is made anew as well.

use std::collections::BTreeMap;
use std::path::{Component, Path, PathBuf};
use std::str::FromStr;

use jiff::{Span, Timestamp, tz::TimeZone};
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};

use crate::common::{
  Access, Context, CrylError, CrylResult, DirectoryListing, Format,
  deserialize, serialize,
};

/// The input of a file that depends on the state file, by reading it or by
/// being made from a file that does. The state file does not keep track of
/// itself, so this input has no version to compare: it only says that the
/// file is written again at the end of a run, see [`Secret::settle`].
///
/// [`Secret::settle`]: crate::common::Secret::settle
pub const STATE_INPUT: &str = "<state>";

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

/// How long a file lasts before it is made again, written the way people
/// write it: `30d`, `1 year 6 months` or `2h 30m`. Months and years are
/// counted in UTC calendar time.
#[derive(Debug, Clone, Copy)]
pub struct Lifetime(Span);

/// The state file a step keeps its secrets in, as the path of the file with
/// the format of its extension, or with the format spelled out
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(untagged)]
pub enum StateFile {
  /// The path of the state file, in the format of its extension
  Path(PathBuf),
  /// The path of the state file and the format it is in
  WithFormat {
    /// The path of the state file
    path: PathBuf,
    /// The format the state file is in
    format: Format,
  },
}

/// The files cryl keeps track of, by their path relative to the state file
/// (see [`key_of`])
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct State {
  #[serde(default)]
  files: BTreeMap<String, Entry>,
}

/// What the state knows of one file
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Entry {
  /// Counts the times the file was made, starting with 1
  pub version: u64,
  /// When the file is to be made again, if ever
  #[serde(default, skip_serializing_if = "Option::is_none")]
  pub expires: Option<Timestamp>,
  /// Whether the file leaked, so that the next run replaces it
  #[serde(default, skip_serializing_if = "std::ops::Not::not")]
  pub leaked: bool,
  /// The secret the file is part of, like the private key of a public key,
  /// or the original of a copy. Only a secret itself can leak.
  #[serde(default, skip_serializing_if = "Option::is_none")]
  pub part_of: Option<String>,
  /// The versions of the files it was made from, when it was made
  #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
  pub inputs: BTreeMap<String, u64>,
  /// The listings it read files with, so that a file that shows up in one
  /// later makes it be made again
  #[serde(default, skip_serializing_if = "Vec::is_empty")]
  pub listings: Vec<RecordedListing>,
}

/// A listing a file was made with
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct RecordedListing {
  /// The directory the listing is of, relative to the state file
  pub root: String,
  /// The listing
  pub listing: DirectoryListing,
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

impl Lifetime {
  /// When a file made at `now` expires
  pub fn expiry(self, now: Timestamp) -> CrylResult<Timestamp> {
    now
      .to_zoned_datetime(TimeZone::UTC)
      .checked_add(self.0)
      .map(|expiry| expiry.timestamp())
      .map_err(|error| {
        CrylError::Validation(format!(
          "The lifetime {self} is too long: {error}"
        ))
      })
  }
}

impl FromStr for Lifetime {
  type Err = CrylError;

  fn from_str(text: &str) -> CrylResult<Self> {
    let span = text.parse::<Span>().map_err(|error| {
      CrylError::Validation(format!("Invalid lifetime '{text}': {error}"))
    })?;
    if span.is_negative() {
      return Err(CrylError::Validation(format!(
        "The lifetime '{text}' is negative"
      )));
    }
    Ok(Self(span))
  }
}

impl std::fmt::Display for Lifetime {
  fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
    write!(formatter, "{:#}", self.0)
  }
}

impl Serialize for Lifetime {
  fn serialize<S: serde::Serializer>(
    &self,
    serializer: S,
  ) -> Result<S::Ok, S::Error> {
    serializer.collect_str(self)
  }
}

impl<'de> Deserialize<'de> for Lifetime {
  fn deserialize<D: serde::Deserializer<'de>>(
    deserializer: D,
  ) -> Result<Self, D::Error> {
    let text = String::deserialize(deserializer)?;
    text.parse().map_err(serde::de::Error::custom)
  }
}

impl JsonSchema for Lifetime {
  fn schema_name() -> std::borrow::Cow<'static, str> {
    "Lifetime".into()
  }

  fn json_schema(_: &mut schemars::SchemaGenerator) -> schemars::Schema {
    schemars::json_schema!({
      "type": "string",
      "description": "How long a file lasts before it is made again, like \
        `30d`, `1 year 6 months` or `2h 30m`",
      "examples": ["30d", "1 year 6 months", "2h 30m"]
    })
  }
}

impl StateFile {
  /// The state file at `path`, in `format` or else the format of its
  /// extension
  pub fn new(path: PathBuf, format: Option<Format>) -> Self {
    match format {
      Some(format) => Self::WithFormat { path, format },
      None => Self::Path(path),
    }
  }

  /// The path of the state file
  pub fn path(&self) -> &Path {
    match self {
      Self::Path(path) | Self::WithFormat { path, .. } => path,
    }
  }

  /// The format of the state file, spelled out or from its extension
  pub fn format(&self) -> CrylResult<Format> {
    match self {
      Self::Path(path) => Format::detect_from_path(path),
      Self::WithFormat { format, .. } => Ok(*format),
    }
  }

  /// The state file with a relative path taken from `directory`, so it
  /// stays the same file wherever the working directory goes. An absolute
  /// path stays as it is.
  pub fn in_directory(self, directory: &Path) -> Self {
    match self {
      Self::Path(path) => Self::Path(directory.join(path)),
      Self::WithFormat { path, format } => Self::WithFormat {
        path: directory.join(path),
        format,
      },
    }
  }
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

  /// Read the state in `file`. A file that is not there is an empty state.
  pub fn load<C: Context>(context: &C, file: &StateFile) -> CrylResult<Self> {
    let format = file.format()?;
    match context.existing(file.path(), Renewal::Keep)? {
      Some(content) => {
        let content = String::from_utf8(content).map_err(|error| {
          CrylError::Validation(format!(
            "The state file {} is not UTF-8: {error}",
            file.path().display()
          ))
        })?;
        Self::parse(&content, format)
      }
      None => Ok(Self::default()),
    }
  }

  /// Write the state to `file`
  pub fn store<C: Context>(
    &self,
    context: &C,
    file: &StateFile,
  ) -> CrylResult<()> {
    let content = self.render(file.format()?)?;
    context.write(
      file.path(),
      content.as_bytes(),
      Access::Private,
      Renewal::Replace,
    )
  }

  /// The entry of the file at `path`
  pub fn entry(&self, path: &str) -> Option<&Entry> {
    self.files.get(path)
  }

  /// Whether the file at `path` depends on the state file, see
  /// [`STATE_INPUT`]
  pub fn depends_on_state(&self, path: &str) -> bool {
    self
      .entry(path)
      .is_some_and(|entry| entry.inputs.contains_key(STATE_INPUT))
  }

  /// The files that are part of the secret at `path`, without the secret
  pub fn parts_of<'a>(
    &'a self,
    path: &'a str,
  ) -> impl Iterator<Item = &'a str> {
    self
      .files
      .iter()
      .filter(move |(_, entry)| entry.part_of.as_deref() == Some(path))
      .map(|(part, _)| part.as_str())
  }

  /// The secret the file at `path` is part of, which is the file itself
  /// unless the state says otherwise
  pub fn owner<'a>(&'a self, path: &'a str) -> &'a str {
    self
      .entry(path)
      .and_then(|entry| entry.part_of.as_deref())
      .unwrap_or(path)
  }

  /// How to make the file at `path` at `now`: a file that is not in the state
  /// or that leaked is replaced, and one that expired or was made from files
  /// that have changed since is made again from them. Files that were made
  /// from a file that changed keep their own keys, because it is that file
  /// that is no longer good and not theirs.
  pub fn renewal(&self, path: &str, now: Timestamp) -> Renewal {
    let Some(entry) = self.entry(path) else {
      return Renewal::Replace;
    };
    if entry.leaked {
      return Renewal::Replace;
    }
    let changed = entry
      .inputs
      .iter()
      .filter(|(input, _)| *input != STATE_INPUT)
      .any(|(input, version)| {
        self.entry(input).map(|input| input.version) != Some(*version)
      });
    let expired = entry.expires.is_some_and(|expires| expires <= now);
    if changed || expired {
      Renewal::Reissue
    } else {
      Renewal::Keep
    }
  }

  /// Remember that the secret at `path` was made at `now`, from the files
  /// `inputs` that it read with `listings` or by name, and expires after
  /// `lifetime`. Its version goes up, it is no longer leaked, and the
  /// versions of the inputs the state knows are written down.
  pub fn record(
    &mut self,
    path: &str,
    inputs: &[&str],
    listings: &[RecordedListing],
    lifetime: Option<Lifetime>,
    now: Timestamp,
  ) -> CrylResult<()> {
    let expires = lifetime.map(|lifetime| lifetime.expiry(now)).transpose()?;
    let entry = Entry {
      version: self.next_version(path),
      expires,
      inputs: self.versions_of(inputs),
      listings: listings.to_vec(),
      ..Entry::default()
    };
    self.files.insert(path.to_string(), entry);
    Ok(())
  }

  /// Remember that the step that makes the secret `secret` wrote the file at
  /// `path` too, like the public key of a private key. Its version goes up
  /// with the secret, so the files made from it follow.
  pub fn record_part(&mut self, path: &str, secret: &str) {
    let entry = Entry {
      version: self.next_version(path),
      part_of: Some(self.owner(secret).to_string()),
      ..Entry::default()
    };
    self.files.insert(path.to_string(), entry);
  }

  /// Remember that the file at `path` is a copy of the file at `source`, so
  /// the files made from the copy follow the original. Its version goes up
  /// only when the original changed since the last copy, and the return says
  /// whether it did.
  ///
  /// A file the state already has as a secret of its own is not a copy: it is
  /// the secret a step made, that this run read back from somewhere else, as
  /// when the state itself comes from a file that holds the secrets in it. It
  /// stays as it is, and so does what is made from it.
  pub fn record_copy(&mut self, path: &str, source: &str) -> bool {
    let own = self
      .entry(path)
      .is_some_and(|entry| entry.part_of.is_none());
    if own {
      return false;
    }
    let inputs = self.versions_of(&[source]);
    let owner = self.owner(source).to_string();
    let unchanged = self.entry(path).is_some_and(|entry| {
      entry.inputs == inputs && entry.part_of.as_ref() == Some(&owner)
    });
    if unchanged {
      return false;
    }
    let entry = Entry {
      version: self.next_version(path),
      part_of: Some(owner),
      inputs,
      ..Entry::default()
    };
    self.files.insert(path.to_string(), entry);
    true
  }

  /// Mark the secret at `path` as leaked, so that the next run replaces it.
  /// A file that is part of a secret can not leak on its own.
  pub fn leak(&mut self, path: &str) -> CrylResult<()> {
    let owner = self.owner(path).to_string();
    match self.files.get_mut(path) {
      Some(_) if owner != path => Err(CrylError::Validation(format!(
        "{path} is part of {owner}, so mark {owner} as leaked instead"
      ))),
      Some(entry) => {
        entry.leaked = true;
        Ok(())
      }
      None => Err(CrylError::Validation(format!(
        "{path} is not in the state, so it can not be marked as leaked"
      ))),
    }
  }

  fn next_version(&self, path: &str) -> u64 {
    self
      .entry(path)
      .map_or(1, |entry| entry.version.saturating_add(1))
  }

  fn versions_of(&self, inputs: &[&str]) -> BTreeMap<String, u64> {
    inputs
      .iter()
      .filter_map(|input| {
        if *input == STATE_INPUT {
          return Some((input.to_string(), 0));
        }
        let version = self.entry(input)?.version;
        Some((input.to_string(), version))
      })
      .collect()
  }
}

/// The path of a file in the state of the state file at `state`, when the
/// paths are relative to the directory `working_directory`: relative to the
/// directory of the state file, so the state does not depend on where the
/// working directory is, and two files with the same relative path in
/// different working directories are not the same file. A file that is not
/// next to or below the state file goes up with `..`.
pub fn key_of(working_directory: &Path, state: &Path, file: &Path) -> String {
  let file = normalize(&working_directory.join(file));
  let state = normalize(&working_directory.join(state));
  let directory = state.parent().unwrap_or(Path::new(""));
  let directory = directory.components().collect::<Vec<_>>();
  let file = file.components().collect::<Vec<_>>();
  let shared = directory
    .iter()
    .zip(&file)
    .take_while(|(left, right)| left == right)
    .count();
  let up = directory.iter().skip(shared).map(|_| Component::ParentDir);
  let down = file.iter().skip(shared).copied();
  let key = joined(&up.chain(down).collect::<PathBuf>());
  if key.is_empty() { ".".to_string() } else { key }
}

/// A path as the state names it, which is how `cryl leak` finds a file: with
/// the `.` and the `..` that cancel out taken away
pub fn normalize_key(key: &str) -> String {
  joined(&normalize(Path::new(key)))
}

fn normalize(path: &Path) -> PathBuf {
  let mut parts = Vec::new();
  for component in path.components() {
    match component {
      Component::CurDir => {}
      Component::ParentDir => match parts.last() {
        Some(Component::Normal(_)) => {
          parts.pop();
        }
        Some(Component::RootDir | Component::Prefix(_)) => {}
        _ => parts.push(component),
      },
      other => parts.push(other),
    }
  }
  parts.into_iter().collect()
}

fn joined(path: &Path) -> String {
  let root = if path.has_root() { "/" } else { "" };
  let parts = path
    .components()
    .filter(|component| !matches!(component, Component::RootDir))
    .map(|component| component.as_os_str().to_string_lossy())
    .collect::<Vec<_>>();
  format!("{root}{}", parts.join("/"))
}

#[cfg(test)]
mod tests {
  use super::*;
  use crate::common::DiskContext;
  use jiff::SignedDuration;
  use tempfile::TempDir;

  fn start() -> Timestamp {
    "2026-01-01T00:00:00Z".parse().unwrap()
  }

  fn after(hours: i64) -> Timestamp {
    start()
      .checked_add(SignedDuration::from_hours(hours))
      .unwrap()
  }

  fn lifetime(text: &str) -> Lifetime {
    text.parse().unwrap()
  }

  #[test]
  fn test_a_file_that_is_not_in_the_state_is_replaced() {
    assert_eq!(State::default().renewal("key", start()), Renewal::Replace);
  }

  #[test]
  fn test_a_fresh_file_is_kept() -> anyhow::Result<()> {
    let mut state = State::default();
    state.record("key", &[], &[], None, start())?;
    assert_eq!(state.renewal("key", after(240_000)), Renewal::Keep);
    Ok(())
  }

  #[test]
  fn test_an_expired_file_is_made_again_from_what_it_is_made_from()
  -> anyhow::Result<()> {
    let mut state = State::default();
    state.record("cert", &[], &[], Some(lifetime("1d")), start())?;
    assert_eq!(state.renewal("cert", after(0)), Renewal::Keep);
    assert_eq!(state.renewal("cert", after(23)), Renewal::Keep);
    assert_eq!(state.renewal("cert", after(24)), Renewal::Reissue);
    assert_eq!(state.renewal("cert", after(48)), Renewal::Reissue);
    Ok(())
  }

  #[test]
  fn test_a_leaked_file_is_replaced_until_it_is_made_again()
  -> anyhow::Result<()> {
    let mut state = State::default();
    state.record("key", &[], &[], Some(lifetime("1d")), start())?;
    state.leak("key")?;
    assert_eq!(state.renewal("key", start()), Renewal::Replace);

    state.record("key", &[], &[], Some(lifetime("1d")), start())?;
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
    state.record("key", &[], &[], None, start())?;
    assert_eq!(state.entry("key").map(|entry| entry.version), Some(1));
    state.record("key", &[], &[], None, after(24))?;
    state.record("key", &[], &[], None, after(48))?;
    assert_eq!(state.entry("key").map(|entry| entry.version), Some(3));
    Ok(())
  }

  #[test]
  fn test_files_follow_the_files_they_are_made_from() -> anyhow::Result<()> {
    let mut state = State::default();
    state.record("root", &[], &[], None, start())?;
    state.record("inter", &["root"], &[], None, start())?;
    state.record("leaf", &["inter"], &[], None, start())?;
    assert_eq!(state.renewal("inter", start()), Renewal::Keep);
    assert_eq!(state.renewal("leaf", start()), Renewal::Keep);

    state.record("root", &[], &[], None, after(24))?;
    assert_eq!(state.renewal("inter", after(24)), Renewal::Reissue);
    assert_eq!(state.renewal("leaf", after(24)), Renewal::Keep);

    state.record("inter", &["root"], &[], None, after(24))?;
    assert_eq!(state.renewal("inter", after(24)), Renewal::Keep);
    assert_eq!(state.renewal("leaf", after(24)), Renewal::Reissue);

    state.record("leaf", &["inter"], &[], None, after(24))?;
    assert_eq!(state.renewal("leaf", after(24)), Renewal::Keep);
    Ok(())
  }

  #[test]
  fn test_a_leaked_file_makes_the_files_made_from_it_reissued()
  -> anyhow::Result<()> {
    let mut state = State::default();
    state.record("ca", &[], &[], None, start())?;
    state.record("leaf", &["ca"], &[], None, start())?;
    state.leak("ca")?;
    assert_eq!(state.renewal("ca", start()), Renewal::Replace);
    assert_eq!(state.renewal("leaf", start()), Renewal::Keep);

    state.record("ca", &[], &[], None, after(24))?;
    assert_eq!(state.renewal("leaf", after(24)), Renewal::Reissue);
    Ok(())
  }

  #[test]
  fn test_only_inputs_in_the_state_are_written_down() -> anyhow::Result<()> {
    let mut state = State::default();
    state.record("key", &[], &[], None, start())?;
    state.record("file", &["key", "imported"], &[], None, start())?;
    let inputs = state.entry("file").map(|entry| entry.inputs.clone());
    assert_eq!(inputs, Some(BTreeMap::from([("key".to_string(), 1)])));

    state.record("imported", &[], &[], None, after(24))?;
    assert_eq!(state.renewal("file", after(24)), Renewal::Keep);
    Ok(())
  }

  fn deep_listing() -> RecordedListing {
    RecordedListing {
      root: ".".to_string(),
      listing: DirectoryListing::Deep,
    }
  }

  #[test]
  fn test_parts_go_up_with_their_secret_and_can_not_leak() -> anyhow::Result<()>
  {
    let mut state = State::default();
    state.record("key", &[], &[], None, start())?;
    state.record_part("key.pub", "key");
    state.record("user", &["key.pub"], &[], None, start())?;
    assert_eq!(state.owner("key.pub"), "key");
    assert_eq!(state.owner("key"), "key");

    let refused = state.leak("key.pub");
    assert!(
      matches!(&refused, Err(CrylError::Validation(message)) if message.contains("mark key")),
      "{refused:?}"
    );

    state.record("key", &[], &[], None, after(1))?;
    state.record_part("key.pub", "key");
    assert_eq!(state.entry("key.pub").map(|entry| entry.version), Some(2));
    assert_eq!(state.renewal("user", after(1)), Renewal::Reissue);
    Ok(())
  }

  #[test]
  fn test_a_copy_follows_its_original_only_when_it_changed()
  -> anyhow::Result<()> {
    let mut state = State::default();
    state.record("key", &[], &[], None, start())?;
    state.record("own", &[], &[], None, start())?;
    assert!(!state.record_copy("own", "key"));
    assert_eq!(state.owner("own"), "own");
    assert!(state.record_copy("copy", "key"));
    assert!(!state.record_copy("copy", "key"));
    state.record("user", &["copy"], &[], None, start())?;
    assert_eq!(state.renewal("user", start()), Renewal::Keep);

    state.record("key", &[], &[], None, after(1))?;
    assert!(state.record_copy("copy", "key"));
    assert_eq!(state.entry("copy").map(|entry| entry.version), Some(2));
    assert_eq!(state.renewal("user", after(1)), Renewal::Reissue);

    assert!(state.record_copy("copy of copy", "copy"));
    assert_eq!(state.owner("copy of copy"), "key");
    assert!(state.leak("copy of copy").is_err());
    Ok(())
  }

  #[test]
  fn test_a_lifetime_is_written_the_way_people_write_it() {
    for text in ["30d", "1 year 6 months", "2h 30m", "1 week", "90 minutes"] {
      assert!(text.parse::<Lifetime>().is_ok(), "{text}");
    }
    for text in ["", "soon", "-1d", "1M"] {
      assert!(
        matches!(text.parse::<Lifetime>(), Err(CrylError::Validation(_))),
        "{text}"
      );
    }
  }

  #[test]
  fn test_a_lifetime_counts_calendar_months_in_utc() -> anyhow::Result<()> {
    let expiry = lifetime("1 month").expiry("2026-01-31T12:00:00Z".parse()?)?;
    assert_eq!(expiry.to_string(), "2026-02-28T12:00:00Z");
    let expiry = lifetime("1 day").expiry(start())?;
    assert_eq!(expiry.to_string(), "2026-01-02T00:00:00Z");
    Ok(())
  }

  #[test]
  fn test_a_lifetime_that_is_too_long_is_refused() -> anyhow::Result<()> {
    let result = State::default().record(
      "key",
      &[],
      &[],
      Some(lifetime("19000 years")),
      start(),
    );
    assert!(matches!(result, Err(CrylError::Validation(_))));
    Ok(())
  }

  #[test]
  fn test_a_lifetime_is_the_same_in_every_format() -> anyhow::Result<()> {
    let original = lifetime("1 year 6 months");
    let json = serde_json::to_string(&original)?;
    let read: Lifetime = serde_json::from_str(&json)?;
    assert_eq!(read.to_string(), original.to_string());
    assert_eq!(read.to_string(), "1y 6mo");
    Ok(())
  }

  #[test]
  fn test_the_state_is_the_same_in_every_format() -> anyhow::Result<()> {
    let mut state = State::default();
    state.record("private/ca.key", &[], &[], Some(lifetime("1d")), start())?;
    state.record(
      "public/ca.crt",
      &["private/ca.key"],
      &[],
      Some(lifetime("1d")),
      start(),
    )?;
    state.record("other", &[], &[deep_listing()], None, start())?;
    state.leak("other")?;
    state.record_part("other.pub", "other");
    state.record_copy("copy", "other.pub");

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

  #[test]
  fn test_a_state_file_is_loaded_and_stored() -> anyhow::Result<()> {
    let temp = TempDir::new()?;
    let file = StateFile::new(temp.path().join("state.yaml"), None);
    let context = DiskContext::default();
    assert_eq!(State::load(&context, &file)?, State::default());

    let mut state = State::default();
    state.record("key", &[], &[], Some(lifetime("1d")), start())?;
    state.store(&context, &file)?;
    assert_eq!(State::load(&context, &file)?, state);
    Ok(())
  }

  #[test]
  fn test_a_state_file_has_the_format_it_is_given_or_its_extension()
  -> anyhow::Result<()> {
    let by_extension = StateFile::new("state.toml".into(), None);
    assert_eq!(by_extension.format()?, Format::Toml);
    let spelled_out = StateFile::new("state".into(), Some(Format::Json));
    assert_eq!(spelled_out.format()?, Format::Json);
    assert!(StateFile::new("state".into(), None).format().is_err());
    Ok(())
  }

  #[test]
  fn test_a_state_file_is_a_path_or_a_path_with_a_format() -> anyhow::Result<()>
  {
    let path: StateFile = serde_json::from_str(r#""a/state.toml""#)?;
    assert_eq!(path.path(), Path::new("a/state.toml"));
    let both: StateFile =
      serde_json::from_str(r#"{ "path": "state", "format": "yaml" }"#)?;
    assert_eq!(both.format()?, Format::Yaml);
    Ok(())
  }

  #[test]
  fn test_a_state_file_in_a_directory_keeps_its_format() -> anyhow::Result<()> {
    let start = Path::new("/start");
    let relative = StateFile::new("a/state.toml".into(), None);
    assert_eq!(
      relative.in_directory(start).path(),
      Path::new("/start/a/state.toml")
    );
    let absolute =
      StateFile::new("/elsewhere/state".into(), Some(Format::Json));
    let absolute = absolute.in_directory(start);
    assert_eq!(absolute.path(), Path::new("/elsewhere/state"));
    assert_eq!(absolute.format()?, Format::Json);
    Ok(())
  }

  #[test]
  fn test_keys_are_relative_to_the_state_file() {
    let key = |state: &str, file: &str| {
      key_of(Path::new("/work"), Path::new(state), Path::new(file))
    };
    assert_eq!(key("state.toml", "key"), "key");
    assert_eq!(key("state.toml", "./a/../b/key"), "b/key");
    assert_eq!(key("a/state.toml", "a/b/key"), "b/key");
    assert_eq!(key("a/state.toml", "key"), "../key");
    assert_eq!(key("a/b/state.toml", "a/c/key"), "../c/key");
    assert_eq!(key("/s/state.toml", "/s/x/key"), "x/key");
    assert_eq!(key("/s/state.toml", "/t/key"), "../t/key");
    assert_eq!(key("state.toml", "/t/key"), "../t/key");
    assert_eq!(key("/s/state.toml", "key"), "../work/key");
    assert_eq!(key("state.toml", "."), ".");
  }

  #[test]
  fn test_the_same_name_in_two_working_directories_is_two_files() {
    let state = Path::new("/store/state.toml");
    let key =
      |directory: &str| key_of(Path::new(directory), state, Path::new("key"));
    assert_eq!(key("/work"), "../work/key");
    assert_eq!(key("/work/sub"), "../work/sub/key");
  }

  #[test]
  fn test_leaking_names_a_file_the_way_the_state_does() {
    assert_eq!(normalize_key("./a//b/../c"), "a/c");
    assert_eq!(normalize_key("key"), "key");
  }
}
