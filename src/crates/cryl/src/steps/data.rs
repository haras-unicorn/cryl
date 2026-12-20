//! The `json`, `yaml` and `toml` steps: write a value as a file in that
//! format, with the content of files in place of its placeholders, or read
//! such a file and write what is in the placeholders back to the files. With
//! a listing instead of a value, the value is the files as a tree.

use std::marker::PhantomData;
use std::path::{Path, PathBuf};

use clap_stdin::FileOrStdin;

use crate::common::Context;
use crate::common::Renewal;
use crate::common::TrackedArguments;
use crate::common::{
  Access, Copied, CrylError, CrylResult, Direction, DirectoryListing, Format,
  Lifetime, Node, StateFile, deserialize, keep_track, serialize,
};
use crate::steps::{Secret, Step, Tracked};

/// What a string value has to be, whole, to be replaced by the content of a
/// file: this, the path of the file, and then [`CLOSE`]
const OPEN: &str = "<<cryl:file:";

/// See [`OPEN`]
const CLOSE: &str = ">>";

/// Move a value between a file in the format the step is named after, and
/// files, in the `direction` it says. Without one it is `export`.
///
/// A string in `value`, whole, that is `<<cryl:file:path>>` is a placeholder
/// for the content of the file at `path`, and nothing is trimmed. Keys are
/// never placeholders.
///
/// On `export`, the file at `name` is the value with the content of the files
/// in place of the placeholders. The state keeps track of it, and it is made
/// from the files.
///
/// On `import`, the file at `name` is read, and `value` is the template it is
/// read with: what is in the file where `value` has a placeholder is written
/// to the file of the placeholder. Everything else in the file is left alone.
/// It has `allow_fail`.
///
/// A step has a `listing` instead of a `value` to move files as a tree: a
/// string is the content of a file and an object is a directory, so the file
/// `db/password` is `password` in `db`. On `export`, the file is the files the
/// listing names, and a `flat` or `deep` listing leaves out the file at `name`
/// itself. On `import`, the files the listing names in the file are written,
/// and anything in it that is not a string or an object is no file.
#[derive(
  Debug, Clone, serde::Serialize, serde::Deserialize, schemars::JsonSchema,
)]
#[schemars(rename = "DataArguments")]
pub struct Arguments {
  /// Whether to write the value as a file (`export`, the default), or to read
  /// a file and write what is where the placeholders are to their files
  /// (`import`)
  #[serde(default, skip_serializing_if = "Option::is_none")]
  pub direction: Option<Direction>,
  /// Path of the file
  pub name: PathBuf,
  /// The value to write, or the template to read the file with. The step has
  /// this or a `listing`.
  #[serde(default, skip_serializing_if = "Option::is_none")]
  pub value: Option<serde_json::Value>,
  /// The files to write as a tree, or to read from the tree in the file. The
  /// step has this or a `value`.
  #[serde(default, skip_serializing_if = "Option::is_none")]
  pub listing: Option<DirectoryListing>,
  /// Succeed without writing when the file is missing, or where it has no
  /// string for a placeholder or a listed file. Only for `import`.
  #[serde(default)]
  pub allow_fail: bool,
  /// The state file the file is kept track of in on `export`, and the files
  /// written on `import`. It is the `state` of the specification if it has
  /// one. `export` needs one of the two, and `import` writes nothing down
  /// without either.
  #[serde(default, skip_serializing_if = "Option::is_none")]
  pub state: Option<StateFile>,
  /// How long the file lasts before it is made again, like `30d` or
  /// `1 year 6 months`. Only for `export`.
  #[serde(default, skip_serializing_if = "Option::is_none")]
  pub lifetime: Option<Lifetime>,
}

/// Move a value, read from a file or stdin in any format, between a file in
/// the format the step is named after and files
#[derive(Debug, Clone, clap::Args)]
pub struct Command {
  /// Path of the file
  pub name: PathBuf,
  /// Format the value is read in
  pub format: Format,
  /// The value, or the listing with `--listing`, `-` for stdin
  pub value: FileOrStdin,
  /// Read a listing of the files instead of a value
  #[arg(long)]
  pub listing: bool,
  /// Whether to write the value as a file or to read one
  #[arg(long, value_enum, default_value_t = Direction::Export)]
  pub direction: Direction,
  /// Succeed without writing when the file is missing, or where it has no
  /// string for a placeholder or a listed file. Only for `import`.
  #[arg(long)]
  pub allow_fail: bool,
  /// Path of the state file the file is kept track of in on `export`, and
  /// the files written on `import`
  #[arg(long)]
  pub state: Option<PathBuf>,
  /// Format of the state file. Without it, the extension decides.
  #[arg(long, requires = "state")]
  pub state_format: Option<Format>,
  /// How long the file lasts before it is made again, like `30d` or
  /// `1 year 6 months`. Only for `export`.
  #[arg(long)]
  pub lifetime: Option<Lifetime>,
}

impl TryFrom<Command> for Arguments {
  type Error = CrylError;

  fn try_from(command: Command) -> CrylResult<Self> {
    let input = command.value.contents()?;
    let (value, listing) = if command.listing {
      (None, Some(deserialize(&input, command.format)?))
    } else {
      (Some(deserialize(&input, command.format)?), None)
    };
    let arguments = Self {
      direction: Some(command.direction),
      name: command.name,
      value,
      listing,
      allow_fail: command.allow_fail,
      state: command
        .state
        .map(|path| StateFile::new(path, command.state_format)),
      lifetime: command.lifetime,
    };
    arguments.validate()?;
    Ok(arguments)
  }
}

/// The format a [`Data`] step writes
pub trait Output {
  /// The format
  const FORMAT: Format;
}

/// Output of the `json` step
#[derive(Debug)]
pub struct Json;

/// Output of the `yaml` step
#[derive(Debug)]
pub struct Yaml;

/// Output of the `toml` step
#[derive(Debug)]
pub struct Toml;

impl Output for Json {
  const FORMAT: Format = Format::Json;
}

impl Output for Yaml {
  const FORMAT: Format = Format::Yaml;
}

impl Output for Toml {
  const FORMAT: Format = Format::Toml;
}

/// See [`Arguments`]
#[derive(Debug)]
pub struct Data<O: Output> {
  arguments: Arguments,
  output: PhantomData<O>,
}

impl<O: Output> Data<O> {
  /// The export direction, which makes a secret
  fn exporting(&self) -> CrylResult<Tracked<Render<O>>> {
    let arguments = &self.arguments;
    Ok(Tracked::<Render<O>>::new(TrackedArguments {
      step: arguments.export()?,
      state: arguments.state.clone(),
      lifetime: arguments.lifetime,
    }))
  }
}

impl<O: Output> Step for Data<O> {
  type Schema = Arguments;
  type Command = Command;
  type Arguments = Arguments;

  fn new(arguments: Arguments) -> Self {
    Self {
      arguments,
      output: PhantomData,
    }
  }

  fn run<C: Context>(&self, context: &C) -> CrylResult<()> {
    match self.arguments.direction() {
      Direction::Export => self.exporting()?.run(context),
      Direction::Import => {
        Read::<O>::new(self.arguments.import()?).run(context)
      }
    }
  }

  fn settle<C: Context>(&self, context: &C) -> CrylResult<()> {
    match self.arguments.direction() {
      Direction::Export => self.exporting()?.settle(context),
      Direction::Import => Ok(()),
    }
  }

  fn exports(&self) -> bool {
    false
  }
}

impl Arguments {
  fn direction(&self) -> Direction {
    self.direction.unwrap_or(Direction::Export)
  }

  /// Whether the arguments fit the direction: no argument of the other
  /// direction
  fn validate(&self) -> CrylResult<()> {
    match self.direction() {
      Direction::Export => self.export().map(|_| ()),
      Direction::Import => self.import().map(|_| ()),
    }
  }

  fn export(&self) -> CrylResult<RenderArguments> {
    if self.allow_fail {
      return Err(CrylError::Validation(String::from(
        "Writing a file has nothing to allow to fail, so it has no \
         `allow_fail`",
      )));
    }
    Ok(RenderArguments {
      name: self.name.clone(),
      content: self.content()?,
    })
  }

  fn import(&self) -> CrylResult<ReadArguments> {
    if self.lifetime.is_some() {
      return Err(CrylError::Validation(String::from(
        "Reading a file makes no secret, so it has no `lifetime`",
      )));
    }
    Ok(ReadArguments {
      name: self.name.clone(),
      content: self.content()?,
      allow_fail: self.allow_fail,
      state: self.state.clone(),
    })
  }

  /// The value or the listing, of which the arguments have one
  fn content(&self) -> CrylResult<Content> {
    match (&self.value, &self.listing) {
      (Some(value), None) => Ok(Content::Value(value.clone())),
      (None, Some(listing)) => Ok(Content::Listing(listing.clone())),
      (Some(_), Some(_)) => Err(CrylError::Validation(String::from(
        "A data step has a `value` or a `listing`, not both",
      ))),
      (None, None) => Err(CrylError::Validation(String::from(
        "A data step needs a `value` or a `listing`",
      ))),
    }
  }
}

/// What a [`Data`] step writes, or reads its file with
#[derive(
  Debug, Clone, serde::Serialize, serde::Deserialize, schemars::JsonSchema,
)]
#[serde(rename_all = "lowercase")]
#[schemars(rename = "DataContent")]
pub enum Content {
  /// A value with placeholders for the content of files
  Value(serde_json::Value),
  /// Files, as a tree of their names
  Listing(DirectoryListing),
}

/// What the `export` direction of [`Data`] runs with
#[derive(
  Debug, Clone, serde::Serialize, serde::Deserialize, schemars::JsonSchema,
)]
#[schemars(rename = "DataRenderArguments")]
pub struct RenderArguments {
  /// Path of the file
  pub name: PathBuf,
  /// What to write
  #[serde(flatten)]
  pub content: Content,
}

impl TryFrom<Command> for RenderArguments {
  type Error = CrylError;

  fn try_from(command: Command) -> CrylResult<Self> {
    Arguments::try_from(command)?.export()
  }
}

/// The `export` direction of [`Data`]. It makes a secret, so it runs as a
/// [`Tracked`] one.
#[derive(Debug)]
pub struct Render<O: Output> {
  arguments: RenderArguments,
  output: PhantomData<O>,
}

impl<O: Output> Secret for Render<O> {
  type Schema = RenderArguments;
  type Command = Command;
  type Arguments = RenderArguments;

  fn new(arguments: RenderArguments) -> Self {
    Self {
      arguments,
      output: PhantomData,
    }
  }

  fn secret(&self) -> PathBuf {
    self.arguments.name.clone()
  }

  fn make<C: Context>(&self, context: &C, renewal: Renewal) -> CrylResult<()> {
    let RenderArguments { name, content } = &self.arguments;
    let value = match content {
      Content::Value(value) => fill(context, value)?,
      Content::Listing(listing) => tree(context, listing)?,
    };
    let text = serialize(&value, O::FORMAT)?;
    context.write(name, text.as_bytes(), Access::Public, renewal)
  }
}

/// The files `listing` names in the working directory, as a value: each one
/// a string, in the objects of the directories on the way to it
fn tree<C: Context>(
  context: &C,
  listing: &DirectoryListing,
) -> CrylResult<serde_json::Value> {
  let mut tree = Node::directory();
  for (listed, content) in context.list(listing)? {
    let content = String::from_utf8_lossy(&content).into_owned();
    tree.insert(&listed.name.to_path()?, content)?;
  }
  Ok(value_of(tree))
}

/// A tree of files as a value
fn value_of(node: Node) -> serde_json::Value {
  use serde_json::Value;
  match node {
    Node::File(content) => Value::String(content),
    Node::Directory(entries) => Value::Object(
      entries
        .into_iter()
        .map(|(name, node)| (name, value_of(node)))
        .collect(),
    ),
  }
}

/// The files in a value: its strings, in the directories its objects are.
/// Anything else in it is no file.
fn node_of(value: &serde_json::Value) -> Option<Node> {
  use serde_json::Value;
  match value {
    Value::String(content) => Some(Node::File(content.clone())),
    Value::Object(entries) => Some(Node::Directory(
      entries
        .iter()
        .filter_map(|(name, item)| Some((name.clone(), node_of(item)?)))
        .collect(),
    )),
    _ => None,
  }
}

/// The value with the content of the files in place of its placeholders
fn fill<C: Context>(
  context: &C,
  value: &serde_json::Value,
) -> CrylResult<serde_json::Value> {
  use serde_json::Value;
  Ok(match value {
    Value::String(text) => match placeholder(text) {
      Some(path) => Value::String(
        String::from_utf8_lossy(&context.read(Path::new(path))?).into_owned(),
      ),
      None => value.clone(),
    },
    Value::Array(items) => Value::Array(
      items
        .iter()
        .map(|item| fill(context, item))
        .collect::<CrylResult<_>>()?,
    ),
    Value::Object(entries) => Value::Object(
      entries
        .iter()
        .map(|(key, item)| Ok((key.clone(), fill(context, item)?)))
        .collect::<CrylResult<_>>()?,
    ),
    other => other.clone(),
  })
}

/// The path of the file a string is the placeholder of, when all of it is one
fn placeholder(text: &str) -> Option<&str> {
  text
    .strip_prefix(OPEN)?
    .strip_suffix(CLOSE)
    .filter(|path| !path.is_empty())
}

/// What the `import` direction of [`Data`] runs with
#[derive(Debug, Clone)]
pub struct ReadArguments {
  /// Path of the file to read
  pub name: PathBuf,
  /// What the file is read with
  pub content: Content,
  /// Whether a missing file, string or listed file is not an error
  pub allow_fail: bool,
  /// The state file the written files are kept track of in
  pub state: Option<StateFile>,
}

/// The `import` direction of [`Data`]. It makes no secret, so it is not
/// tracked, but the files it writes are copies of the file it reads.
#[derive(Debug)]
pub struct Read<O: Output> {
  arguments: ReadArguments,
  output: PhantomData<O>,
}

impl<O: Output> Read<O> {
  /// Make the step from its arguments
  pub fn new(arguments: ReadArguments) -> Self {
    Self {
      arguments,
      output: PhantomData,
    }
  }

  /// Read the file, write what is where the placeholders are, and keep track
  /// of the files
  pub fn run<C: Context>(&self, context: &C) -> CrylResult<()> {
    let ReadArguments {
      name,
      content,
      allow_fail,
      state,
    } = &self.arguments;

    if !context.is_file(name) {
      if *allow_fail {
        return Ok(());
      }
      return Err(CrylError::Validation(format!(
        "The file to read the secrets from is missing: {name:?}"
      )));
    }
    let data: serde_json::Value =
      deserialize(&String::from_utf8_lossy(&context.read(name)?), O::FORMAT)?;

    let found = match content {
      Content::Value(template) => {
        let mut found = Vec::new();
        find(template, Some(&data), &mut found);
        found
      }
      Content::Listing(listing) => listed(&data, listing, *allow_fail)?,
    };
    let working_directory = context.current_directory()?;
    let mut copies = Vec::new();
    for (path, content) in found {
      match content {
        Some(content) => {
          context.write(
            &path,
            content.as_bytes(),
            Access::Private,
            Renewal::Replace,
          )?;
          copies.push(Copied {
            from: working_directory.join(name),
            to: working_directory.join(&path),
          });
        }
        None if *allow_fail => {}
        None => {
          return Err(CrylError::Validation(format!(
            "{name:?} has no string where the placeholder of {path:?} is"
          )));
        }
      }
    }
    keep_track(context, state.as_ref(), &working_directory, &copies)
  }
}

/// The files `listing` names in the tree in `data`, each by its name and with
/// its content
fn listed(
  data: &serde_json::Value,
  listing: &DirectoryListing,
  allow_fail: bool,
) -> CrylResult<Vec<(PathBuf, Option<String>)>> {
  let tree = node_of(data).unwrap_or_else(Node::directory);
  tree
    .list(listing, allow_fail)?
    .into_iter()
    .map(|(listed, content)| {
      let content = String::from_utf8_lossy(&content).into_owned();
      Ok((listed.name.to_path()?, Some(content)))
    })
    .collect()
}

/// The files of the placeholders in `template`, each with the string `data`
/// has in the same place, if it has one
fn find(
  template: &serde_json::Value,
  data: Option<&serde_json::Value>,
  found: &mut Vec<(PathBuf, Option<String>)>,
) {
  use serde_json::Value;
  match template {
    Value::String(text) => {
      if let Some(path) = placeholder(text) {
        let content = data.and_then(Value::as_str).map(String::from);
        found.push((PathBuf::from(path), content));
      }
    }
    Value::Array(items) => {
      for (index, item) in items.iter().enumerate() {
        find(item, data.and_then(|data| data.get(index)), found);
      }
    }
    Value::Object(entries) => {
      for (key, item) in entries {
        find(item, data.and_then(|data| data.get(key.as_str())), found);
      }
    }
    _ => {}
  }
}

#[cfg(test)]
mod tests {
  use super::*;
  use crate::common::DiskContext;
  use crate::common::State;
  use crate::common::TempCurrentDir;
  use serde_json::json;
  use serial_test::serial;
  use std::os::unix::fs::PermissionsExt;
  use std::str::FromStr;
  use tempfile::TempDir;

  fn value() -> serde_json::Value {
    json!({
      "name": "test",
      "nested": { "list": [1, 2, 3], "flag": true },
    })
  }

  fn data<O: Output>(name: &Path, renewal: Renewal) -> CrylResult<()> {
    Render::<O>::new(RenderArguments {
      name: name.to_path_buf(),
      content: Content::Value(value()),
    })
    .make(&DiskContext::default(), renewal)
  }

  #[test]
  fn test_data_formats() -> anyhow::Result<()> {
    let temp = TempDir::new()?;
    let json = temp.path().join("subdir").join("out.json");
    let yaml = temp.path().join("out.yaml");
    let toml = temp.path().join("out.toml");

    data::<Json>(&json, Renewal::Keep)?;
    data::<Yaml>(&yaml, Renewal::Keep)?;
    data::<Toml>(&toml, Renewal::Keep)?;

    let read = |path: &Path, format| -> anyhow::Result<serde_json::Value> {
      Ok(deserialize(&std::fs::read_to_string(path)?, format)?)
    };
    assert_eq!(read(&json, Format::Json)?, value());
    assert_eq!(read(&yaml, Format::Yaml)?, value());
    assert_eq!(read(&toml, Format::Toml)?, value());
    let mode = std::fs::metadata(&json)?.permissions().mode() & 0o777;
    assert_eq!(mode, 0o644);
    assert!(!temp.path().join("subdir").join("out.format").exists());
    Ok(())
  }

  #[test]
  fn test_data_renew() -> anyhow::Result<()> {
    let temp = TempDir::new()?;
    let path = temp.path().join("out.json");
    std::fs::write(&path, "existing")?;

    data::<Json>(&path, Renewal::Keep)?;
    assert_eq!(std::fs::read_to_string(&path)?, "existing");

    data::<Json>(&path, Renewal::Replace)?;
    assert_ne!(std::fs::read_to_string(&path)?, "existing");
    Ok(())
  }

  #[test]
  fn test_data_command_reads_any_format() -> anyhow::Result<()> {
    let temp = TempDir::new()?;
    let source = temp.path().join("source.toml");
    std::fs::write(&source, "name = \"test\"\n[nested]\nflag = true\n")?;

    let arguments = Arguments::try_from(Command {
      name: PathBuf::from("out.json"),
      format: Format::Toml,
      value: FileOrStdin::from_str(&source.to_string_lossy())?,
      listing: false,
      direction: Direction::Export,
      allow_fail: false,
      state: None,
      state_format: None,
      lifetime: None,
    })?;

    assert_eq!(
      arguments.value,
      Some(json!({ "name": "test", "nested": { "flag": true } }))
    );
    Ok(())
  }

  #[test]
  fn test_data_command_missing_source() -> anyhow::Result<()> {
    let temp = TempDir::new()?;
    let result = Arguments::try_from(Command {
      name: PathBuf::from("out.json"),
      format: Format::Json,
      value: FileOrStdin::from_str(
        &temp.path().join("missing.json").to_string_lossy(),
      )?,
      listing: false,
      direction: Direction::Export,
      allow_fail: false,
      state: None,
      state_format: None,
      lifetime: None,
    });
    assert!(result.is_err());
    Ok(())
  }

  fn template() -> serde_json::Value {
    json!({
      "user": "<<cryl:file:secrets/user>>",
      "database": {
        "password": "<<cryl:file:secrets/password>>",
        "hosts": ["a", "<<cryl:file:secrets/host>>"],
      },
      "plain": "kept",
      "<<cryl:file:secrets/key>>": "keys are not placeholders",
      "part": "x <<cryl:file:secrets/user>> y",
      "number": 3,
    })
  }

  #[test]
  #[serial(working_directory)]
  fn test_data_fills_the_placeholders_with_the_files() -> anyhow::Result<()> {
    let _temp = TempCurrentDir::new()?;
    std::fs::create_dir_all("secrets")?;
    std::fs::write("secrets/user", " admin\n")?;
    std::fs::write("secrets/password", "pa\"ss")?;
    std::fs::write("secrets/host", "db.example")?;

    Render::<Json>::new(RenderArguments {
      name: PathBuf::from("out.json"),
      content: Content::Value(template()),
    })
    .make(&DiskContext::default(), Renewal::Keep)?;

    let written: serde_json::Value =
      serde_json::from_str(&std::fs::read_to_string("out.json")?)?;
    assert_eq!(
      written,
      json!({
        "user": " admin\n",
        "database": { "password": "pa\"ss", "hosts": ["a", "db.example"] },
        "plain": "kept",
        "<<cryl:file:secrets/key>>": "keys are not placeholders",
        "part": "x <<cryl:file:secrets/user>> y",
        "number": 3,
      })
    );
    Ok(())
  }

  #[test]
  #[serial(working_directory)]
  fn test_data_with_a_missing_file_is_an_error() -> anyhow::Result<()> {
    let _temp = TempCurrentDir::new()?;

    let result = Render::<Yaml>::new(RenderArguments {
      name: PathBuf::from("out.yaml"),
      content: Content::Value(json!({ "user": "<<cryl:file:missing>>" })),
    })
    .make(&DiskContext::default(), Renewal::Keep);

    assert!(result.is_err());
    assert!(!Path::new("out.yaml").exists());
    Ok(())
  }

  fn read_with(
    name: &str,
    allow_fail: bool,
    state: Option<StateFile>,
  ) -> CrylResult<()> {
    Read::<Toml>::new(ReadArguments {
      name: PathBuf::from(name),
      content: Content::Value(template()),
      allow_fail,
      state,
    })
    .run(&DiskContext::default())
  }

  fn export_all() -> anyhow::Result<()> {
    std::fs::create_dir_all("secrets")?;
    std::fs::write("secrets/user", " admin\n")?;
    std::fs::write("secrets/password", "pa\"ss")?;
    std::fs::write("secrets/host", "db.example")?;
    Render::<Toml>::new(RenderArguments {
      name: PathBuf::from("out.toml"),
      content: Content::Value(json!({
        "user": "<<cryl:file:secrets/user>>",
        "database": {
          "password": "<<cryl:file:secrets/password>>",
          "hosts": ["a", "<<cryl:file:secrets/host>>"],
        },
        "plain": "kept",
        "part": "x <<cryl:file:secrets/user>> y",
        "number": 3,
      })),
    })
    .make(&DiskContext::default(), Renewal::Keep)?;
    Ok(())
  }

  #[test]
  #[serial(working_directory)]
  fn test_data_import_gives_back_what_export_took() -> anyhow::Result<()> {
    let _temp = TempCurrentDir::new()?;
    export_all()?;
    std::fs::remove_dir_all("secrets")?;

    read_with("out.toml", true, None)?;

    assert_eq!(std::fs::read_to_string("secrets/user")?, " admin\n");
    assert_eq!(std::fs::read_to_string("secrets/password")?, "pa\"ss");
    assert_eq!(std::fs::read_to_string("secrets/host")?, "db.example");
    assert!(!Path::new("secrets/key").exists());
    let mode = std::fs::metadata("secrets/user")?.permissions().mode() & 0o777;
    assert_eq!(mode, 0o600);
    Ok(())
  }

  #[test]
  #[serial(working_directory)]
  fn test_data_import_missing_file_and_missing_string() -> anyhow::Result<()> {
    let _temp = TempCurrentDir::new()?;

    read_with("missing.toml", true, None)?;
    assert!(read_with("missing.toml", false, None).is_err());

    std::fs::write("short.toml", "user = \"admin\"\nnumber = 3\n")?;
    assert!(read_with("short.toml", false, None).is_err());
    read_with("short.toml", true, None)?;
    assert_eq!(std::fs::read_to_string("secrets/user")?, "admin");
    assert!(!Path::new("secrets/password").exists());
    Ok(())
  }

  #[test]
  #[serial(working_directory)]
  fn test_data_import_keeps_track_of_what_it_writes() -> anyhow::Result<()> {
    let _temp = TempCurrentDir::new()?;
    export_all()?;
    std::fs::remove_dir_all("secrets")?;
    let file = StateFile::new(PathBuf::from("state.toml"), None);
    let context = DiskContext::default();
    let mut state = State::default();
    state.record("out.toml", &[], &[], None, jiff::Timestamp::now())?;
    state.store(&context, &file)?;

    read_with("out.toml", true, Some(file.clone()))?;

    let state = State::load(&context, &file)?;
    assert_eq!(state.owner("secrets/user"), "out.toml");
    assert_eq!(state.owner("secrets/host"), "out.toml");
    Ok(())
  }

  #[test]
  fn test_the_arguments_fit_the_direction() {
    let arguments = |direction, allow_fail, lifetime: Option<&str>| Arguments {
      direction,
      name: PathBuf::from("out.json"),
      value: Some(json!({})),
      listing: None,
      allow_fail,
      state: None,
      lifetime: lifetime.and_then(|text| text.parse().ok()),
    };

    assert!(arguments(None, false, Some("1d")).validate().is_ok());
    assert!(arguments(None, true, None).validate().is_err());
    assert!(
      arguments(Some(Direction::Import), true, None)
        .validate()
        .is_ok()
    );
    assert!(
      arguments(Some(Direction::Import), false, Some("1d"))
        .validate()
        .is_err()
    );
  }

  #[test]
  fn test_the_arguments_have_a_value_or_a_listing() {
    let arguments = |value: Option<serde_json::Value>, listing| Arguments {
      direction: None,
      name: PathBuf::from("out.json"),
      value,
      listing,
      allow_fail: false,
      state: None,
      lifetime: None,
    };

    assert!(arguments(Some(json!({})), None).validate().is_ok());
    assert!(
      arguments(None, Some(DirectoryListing::Flat))
        .validate()
        .is_ok()
    );
    assert!(
      arguments(Some(json!({})), Some(DirectoryListing::Flat))
        .validate()
        .is_err()
    );
    assert!(arguments(None, None).validate().is_err());
  }

  fn render_listing(listing: DirectoryListing) -> CrylResult<()> {
    Render::<Yaml>::new(RenderArguments {
      name: PathBuf::from("out.yaml"),
      content: Content::Listing(listing),
    })
    .make(&DiskContext::default(), Renewal::Replace)
  }

  fn read_yaml(path: &str) -> anyhow::Result<serde_json::Value> {
    Ok(deserialize(&std::fs::read_to_string(path)?, Format::Yaml)?)
  }

  #[test]
  #[serial(working_directory)]
  fn test_data_with_a_listing_writes_the_files_as_a_tree() -> anyhow::Result<()>
  {
    let _temp = TempCurrentDir::new()?;
    std::fs::create_dir_all("db")?;
    std::fs::write("user", "admin")?;
    std::fs::write("db/password", "pa\"ss\n")?;

    render_listing(DirectoryListing::Deep)?;
    assert_eq!(
      read_yaml("out.yaml")?,
      json!({ "user": "admin", "db": { "password": "pa\"ss\n" } })
    );

    render_listing(DirectoryListing::Map(
      [("database/password".into(), "db/password".into())].into(),
    ))?;
    assert_eq!(
      read_yaml("out.yaml")?,
      json!({ "database": { "password": "pa\"ss\n" } })
    );
    Ok(())
  }

  #[test]
  #[serial(working_directory)]
  fn test_data_with_a_listing_is_not_made_from_itself() -> anyhow::Result<()> {
    let _temp = TempCurrentDir::new()?;
    std::fs::write("user", "admin")?;
    let file = StateFile::new(PathBuf::from("state/state.toml"), None);
    let step = Data::<Yaml>::new(Arguments {
      direction: None,
      name: PathBuf::from("out.yaml"),
      value: None,
      listing: Some(DirectoryListing::Flat),
      allow_fail: false,
      state: Some(file.clone()),
      lifetime: None,
    });
    let context = DiskContext::default();

    step.run(&context)?;
    let mut state = State::load(&context, &file)?;
    state.leak("../out.yaml")?;
    state.store(&context, &file)?;
    step.run(&context)?;

    assert_eq!(read_yaml("out.yaml")?, json!({ "user": "admin" }));
    let state = State::load(&context, &file)?;
    assert!(
      state
        .entry("../out.yaml")
        .is_some_and(|entry| entry.version == 2)
    );
    Ok(())
  }

  #[test]
  #[serial(working_directory)]
  fn test_data_import_with_a_listing_writes_the_files_of_the_tree()
  -> anyhow::Result<()> {
    let _temp = TempCurrentDir::new()?;
    std::fs::write(
      "in.yaml",
      "user: admin\ndb:\n  password: secret\nnumber: 3\n",
    )?;
    let read = |listing, allow_fail| {
      Read::<Yaml>::new(ReadArguments {
        name: PathBuf::from("in.yaml"),
        content: Content::Listing(listing),
        allow_fail,
        state: None,
      })
      .run(&DiskContext::default())
    };

    read(DirectoryListing::Deep, false)?;
    assert_eq!(std::fs::read_to_string("user")?, "admin");
    assert_eq!(std::fs::read_to_string("db/password")?, "secret");
    assert!(!Path::new("number").exists());
    let mode = std::fs::metadata("user")?.permissions().mode() & 0o777;
    assert_eq!(mode, 0o600);

    let missing = DirectoryListing::List(vec!["number".into()]);
    assert!(read(missing.clone(), false).is_err());
    read(missing, true)?;
    Ok(())
  }
}
