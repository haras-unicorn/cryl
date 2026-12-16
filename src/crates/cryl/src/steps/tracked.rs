//! Steps that make secrets, and what keeps track of them: [`Tracked`] reads
//! the state around such a step, tells it whether to keep, reissue or
//! replace its secret, and writes down what happened.

use std::path::{Path, PathBuf};

use jiff::Timestamp;

use crate::common::{CrylError, CrylResult, DirectoryListing, Format};
use crate::context::Context;
use crate::state::{Lifetime, Renewal, State, StateFile, key_of};
use crate::steps::Step;

/// A step that makes a secret: a file the state keeps track of. It is made
/// when it is not in the state, when it expired or leaked, and when a file
/// it is made from was made again.
pub trait Secret: Sized {
  /// Arguments as written in a specification
  type Schema: serde::Serialize
    + serde::de::DeserializeOwned
    + schemars::JsonSchema;

  /// Arguments as given on the command line
  type Command: clap::Args;

  /// Arguments the step runs with
  type Arguments: From<Self::Schema>
    + TryFrom<Self::Command, Error: Into<CrylError>>;

  /// Whether the step has a key that [`Renewal::Reissue`] keeps while it makes
  /// the files that go with the key again, like a certificate. Without one,
  /// reissuing is replacing.
  const KEEPS_KEY: bool = false;

  /// Make the step from its arguments
  fn new(arguments: Self::Arguments) -> Self;

  /// The file the state keeps track of: the secret itself, and not what is
  /// made from it, like a public key
  fn secret(&self) -> PathBuf;

  /// The files the secret is made from
  fn inputs(&self) -> Inputs {
    Inputs::Files(Vec::new())
  }

  /// Make the secret in the current working directory, as `renewal` says. A
  /// step without a key never gets [`Renewal::Reissue`].
  fn make<C: Context>(&self, context: &C, renewal: Renewal) -> CrylResult<()>;
}

/// The files a secret is made from
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Inputs {
  /// These files
  Files(Vec<PathBuf>),
  /// Every secret in the state, because the step collects files it can not
  /// name beforehand
  Everything,
}

impl Inputs {
  /// What a step that reads the files of `listing` is made from
  pub fn of(listing: &DirectoryListing) -> Self {
    match listing {
      DirectoryListing::Flat | DirectoryListing::Deep => Self::Everything,
      DirectoryListing::List(paths) => Self::Files(paths.clone()),
      DirectoryListing::Map(map) => {
        Self::Files(map.values().cloned().collect())
      }
    }
  }
}

/// A [`Secret`] with the state file it is kept track of in and how long it
/// lasts. This is what runs as a step.
#[derive(Debug)]
pub struct Tracked<S: Secret> {
  secret: S,
  state: Option<StateFile>,
  lifetime: Option<Lifetime>,
}

/// Arguments of a secret in a specification: its own, and where it is kept
/// track of. Its schema is the schema of the step, with the properties that
/// keep track of the secret added.
#[derive(Debug, Clone, serde::Serialize, serde::Deserialize)]
pub struct TrackedSchema<T> {
  /// The arguments of the step
  #[serde(flatten)]
  pub step: T,
  /// The state file this secret is kept track of in
  #[serde(default, skip_serializing_if = "Option::is_none")]
  pub state: Option<StateFile>,
  /// How long the secret lasts
  #[serde(default, skip_serializing_if = "Option::is_none")]
  pub lifetime: Option<Lifetime>,
}

/// The properties that keep track of a secret, for its schema
#[derive(schemars::JsonSchema)]
#[schemars(rename = "Tracking")]
struct Tracking {
  /// The state file this secret is kept track of in, which is the `state` of
  /// the specification if it has one. One of the two is needed.
  #[expect(dead_code, reason = "Only its schema is used")]
  state: Option<StateFile>,
  /// How long the secret lasts before it is made again, like `30d` or
  /// `1 year 6 months`. Without it, the secret does not expire.
  #[expect(dead_code, reason = "Only its schema is used")]
  lifetime: Option<Lifetime>,
}

impl<T: schemars::JsonSchema> schemars::JsonSchema for TrackedSchema<T> {
  fn schema_name() -> std::borrow::Cow<'static, str> {
    format!("Tracked{}", T::schema_name()).into()
  }

  fn json_schema(
    generator: &mut schemars::SchemaGenerator,
  ) -> schemars::Schema {
    let mut schema = T::json_schema(generator);
    let tracking = <Tracking as schemars::JsonSchema>::json_schema(generator);
    let tracked = tracking
      .get("properties")
      .and_then(serde_json::Value::as_object)
      .cloned()
      .unwrap_or_default();
    let properties = schema
      .ensure_object()
      .entry("properties")
      .or_insert_with(|| serde_json::json!({}));
    if let Some(properties) = properties.as_object_mut() {
      properties.extend(tracked);
    }
    schema
  }
}

/// Arguments of a secret on the command line: its own, and where it is kept
/// track of
#[derive(Debug, Clone, clap::Args)]
pub struct TrackedCommand<C: clap::Args> {
  /// The arguments of the step
  #[command(flatten)]
  pub step: C,
  /// Path of the state file this secret is kept track of in
  #[arg(long)]
  pub state: Option<PathBuf>,
  /// Format of the state file. Without it, the extension decides.
  #[arg(long, requires = "state")]
  pub state_format: Option<Format>,
  /// How long the secret lasts before it is made again, like `30d` or
  /// `1 year 6 months`. Without it, the secret does not expire.
  #[arg(long)]
  pub lifetime: Option<Lifetime>,
}

/// What a [`Tracked`] runs with
#[derive(Debug, Clone)]
pub struct TrackedArguments<A> {
  /// The arguments of the step
  pub step: A,
  /// The state file the secret is kept track of in
  pub state: Option<StateFile>,
  /// How long the secret lasts
  pub lifetime: Option<Lifetime>,
}

impl<T, A: From<T>> From<TrackedSchema<T>> for TrackedArguments<A> {
  fn from(schema: TrackedSchema<T>) -> Self {
    Self {
      step: schema.step.into(),
      state: schema.state,
      lifetime: schema.lifetime,
    }
  }
}

impl<C, A> TryFrom<TrackedCommand<C>> for TrackedArguments<A>
where
  C: clap::Args,
  A: TryFrom<C, Error: Into<CrylError>>,
{
  type Error = CrylError;

  fn try_from(command: TrackedCommand<C>) -> CrylResult<Self> {
    Ok(Self {
      step: command.step.try_into().map_err(Into::into)?,
      state: command
        .state
        .map(|path| StateFile::new(path, command.state_format)),
      lifetime: command.lifetime,
    })
  }
}

impl<S: Secret> Step for Tracked<S> {
  type Schema = TrackedSchema<S::Schema>;
  type Command = TrackedCommand<S::Command>;
  type Arguments = TrackedArguments<S::Arguments>;

  fn new(arguments: Self::Arguments) -> Self {
    Self {
      secret: S::new(arguments.step),
      state: arguments.state,
      lifetime: arguments.lifetime,
    }
  }

  fn run<C: Context>(&self, context: &C) -> CrylResult<()> {
    self.run_at(context, context.now())
  }

  fn exports(&self) -> bool {
    false
  }
}

impl<S: Secret> Tracked<S> {
  fn run_at<C: Context>(&self, context: &C, now: Timestamp) -> CrylResult<()> {
    let secret = self.secret.secret();
    let file = self.state_file(context, &secret)?;
    let directory = context.current_directory()?;
    let key = key_of(&directory, file.path(), &secret);
    let mut state = State::load(context, file)?;

    let renewal = self.renewal(context, &state, &key, &secret, now)?;
    tracing::info!(secret = key, renewal = ?renewal, "Making the secret");
    self.secret.make(context, renewal)?;
    if renewal == Renewal::Keep {
      return Ok(());
    }

    let inputs = self.input_keys(&directory, file.path(), &state, &key);
    let inputs = inputs.iter().map(String::as_str).collect::<Vec<_>>();
    state.record(&key, &inputs, self.lifetime, now)?;
    state.store(context, file)
  }

  fn state_file<'a, C: Context>(
    &'a self,
    context: &'a C,
    secret: &Path,
  ) -> CrylResult<&'a StateFile> {
    self
      .state
      .as_ref()
      .or_else(|| context.default_state())
      .ok_or_else(|| {
        CrylError::Validation(format!(
          "The secret {} has no state file: give its step a `state`, or the \
           specification one",
          secret.display()
        ))
      })
  }

  /// A secret that is gone is made again whatever the state says, and one
  /// without a key to keep can only be replaced
  fn renewal<C: Context>(
    &self,
    context: &C,
    state: &State,
    key: &str,
    secret: &Path,
    now: Timestamp,
  ) -> CrylResult<Renewal> {
    if context.existing(secret, Renewal::Keep)?.is_none() {
      return Ok(Renewal::Replace);
    }
    Ok(match state.renewal(key, now) {
      Renewal::Reissue if !S::KEEPS_KEY => Renewal::Replace,
      renewal => renewal,
    })
  }

  fn input_keys(
    &self,
    directory: &Path,
    state_path: &Path,
    state: &State,
    key: &str,
  ) -> Vec<String> {
    match self.secret.inputs() {
      Inputs::Files(paths) => paths
        .iter()
        .map(|path| key_of(directory, state_path, path))
        .collect(),
      Inputs::Everything => state
        .paths()
        .filter(|path| *path != key)
        .map(str::to_string)
        .collect(),
    }
  }
}

#[cfg(test)]
mod tests {
  use std::cell::RefCell;

  use tempfile::TempDir;

  use super::*;
  use crate::common::Access;
  use crate::context::DiskContext;
  use jiff::SignedDuration;

  #[derive(
    Debug,
    Clone,
    serde::Serialize,
    serde::Deserialize,
    schemars::JsonSchema,
    clap::Args,
  )]
  struct Made {
    file: PathBuf,
    from: Vec<PathBuf>,
  }

  #[derive(Debug)]
  struct Probe<const KEYED: bool> {
    made: Made,
    renewals: RefCell<Vec<Renewal>>,
  }

  impl<const KEYED: bool> Secret for Probe<KEYED> {
    type Schema = Made;
    type Command = Made;
    type Arguments = Made;

    const KEEPS_KEY: bool = KEYED;

    fn new(made: Made) -> Self {
      Self {
        made,
        renewals: RefCell::new(Vec::new()),
      }
    }

    fn secret(&self) -> PathBuf {
      self.made.file.clone()
    }

    fn inputs(&self) -> Inputs {
      Inputs::Files(self.made.from.clone())
    }

    fn make<C: Context>(
      &self,
      context: &C,
      renewal: Renewal,
    ) -> CrylResult<()> {
      self.renewals.borrow_mut().push(renewal);
      context.write(&self.made.file, b"made", Access::Private, Renewal::Replace)
    }
  }

  struct Setup {
    temp: TempDir,
    context: DiskContext,
  }

  impl Setup {
    fn new() -> anyhow::Result<Self> {
      Ok(Self {
        temp: TempDir::new()?,
        context: DiskContext::default(),
      })
    }

    fn path(&self, name: &str) -> PathBuf {
      self.temp.path().join(name)
    }

    fn state(&self) -> StateFile {
      StateFile::new(self.path("state.toml"), None)
    }

    fn probe<const KEYED: bool>(
      &self,
      file: &str,
      from: &[&str],
      lifetime: Option<&str>,
    ) -> anyhow::Result<Tracked<Probe<KEYED>>> {
      Ok(Tracked::new(TrackedArguments {
        step: Made {
          file: self.path(file),
          from: from.iter().map(|name| self.path(name)).collect(),
        },
        state: Some(self.state()),
        lifetime: lifetime.map(str::parse).transpose()?,
      }))
    }

    fn state_of(&self, key: &str) -> anyhow::Result<Option<u64>> {
      let state = State::load(&self.context, &self.state())?;
      Ok(state.entry(key).map(|entry| entry.version))
    }
  }

  fn at(hours: i64) -> anyhow::Result<Timestamp> {
    let start: Timestamp = "2026-01-01T00:00:00Z".parse()?;
    Ok(start.checked_add(SignedDuration::from_hours(hours))?)
  }

  #[test]
  fn test_a_secret_is_made_once_and_then_kept() -> anyhow::Result<()> {
    let setup = Setup::new()?;
    let step = setup.probe::<false>("key", &[], None)?;

    step.run_at(&setup.context, at(0)?)?;
    step.run_at(&setup.context, at(1000)?)?;

    assert_eq!(
      *step.secret.renewals.borrow(),
      [Renewal::Replace, Renewal::Keep]
    );
    assert_eq!(setup.state_of("key")?, Some(1));
    Ok(())
  }

  #[test]
  fn test_a_secret_that_is_gone_is_made_again() -> anyhow::Result<()> {
    let setup = Setup::new()?;
    let step = setup.probe::<false>("key", &[], None)?;
    step.run_at(&setup.context, at(0)?)?;

    std::fs::remove_file(setup.path("key"))?;
    step.run_at(&setup.context, at(1)?)?;

    assert_eq!(
      *step.secret.renewals.borrow(),
      [Renewal::Replace, Renewal::Replace]
    );
    assert_eq!(setup.state_of("key")?, Some(2));
    Ok(())
  }

  #[test]
  fn test_an_expired_secret_with_a_key_is_reissued() -> anyhow::Result<()> {
    let setup = Setup::new()?;
    let step = setup.probe::<true>("cert", &[], Some("1d"))?;

    step.run_at(&setup.context, at(0)?)?;
    step.run_at(&setup.context, at(23)?)?;
    step.run_at(&setup.context, at(24)?)?;

    assert_eq!(
      *step.secret.renewals.borrow(),
      [Renewal::Replace, Renewal::Keep, Renewal::Reissue]
    );
    assert_eq!(setup.state_of("cert")?, Some(2));
    Ok(())
  }

  #[test]
  fn test_an_expired_secret_without_a_key_is_replaced() -> anyhow::Result<()> {
    let setup = Setup::new()?;
    let step = setup.probe::<false>("key", &[], Some("1d"))?;

    step.run_at(&setup.context, at(0)?)?;
    step.run_at(&setup.context, at(24)?)?;

    assert_eq!(
      *step.secret.renewals.borrow(),
      [Renewal::Replace, Renewal::Replace]
    );
    Ok(())
  }

  #[test]
  fn test_a_leaked_secret_is_replaced_and_the_secrets_made_from_it_reissued()
  -> anyhow::Result<()> {
    let setup = Setup::new()?;
    let ca = setup.probe::<true>("ca", &[], None)?;
    let leaf = setup.probe::<true>("leaf", &["ca"], None)?;
    ca.run_at(&setup.context, at(0)?)?;
    leaf.run_at(&setup.context, at(0)?)?;

    let mut state = State::load(&setup.context, &setup.state())?;
    state.leak("ca")?;
    state.store(&setup.context, &setup.state())?;

    ca.run_at(&setup.context, at(1)?)?;
    leaf.run_at(&setup.context, at(1)?)?;
    ca.run_at(&setup.context, at(2)?)?;
    leaf.run_at(&setup.context, at(2)?)?;

    assert_eq!(
      *ca.secret.renewals.borrow(),
      [Renewal::Replace, Renewal::Replace, Renewal::Keep]
    );
    assert_eq!(
      *leaf.secret.renewals.borrow(),
      [Renewal::Replace, Renewal::Reissue, Renewal::Keep]
    );
    Ok(())
  }

  #[test]
  fn test_a_secret_made_from_everything_follows_every_secret()
  -> anyhow::Result<()> {
    struct All(Probe<false>);
    impl Secret for All {
      type Schema = Made;
      type Command = Made;
      type Arguments = Made;
      fn new(made: Made) -> Self {
        Self(Probe::new(made))
      }
      fn secret(&self) -> PathBuf {
        self.0.secret()
      }
      fn inputs(&self) -> Inputs {
        Inputs::Everything
      }
      fn make<C: Context>(
        &self,
        context: &C,
        renewal: Renewal,
      ) -> CrylResult<()> {
        self.0.make(context, renewal)
      }
    }
    let setup = Setup::new()?;
    let one = setup.probe::<false>("one", &[], None)?;
    let all = Tracked::<All>::new(TrackedArguments {
      step: Made {
        file: setup.path("all"),
        from: Vec::new(),
      },
      state: Some(setup.state()),
      lifetime: None,
    });

    one.run_at(&setup.context, at(0)?)?;
    all.run_at(&setup.context, at(0)?)?;
    all.run_at(&setup.context, at(1)?)?;
    std::fs::remove_file(setup.path("one"))?;
    one.run_at(&setup.context, at(2)?)?;
    all.run_at(&setup.context, at(2)?)?;

    assert_eq!(
      *all.secret.0.renewals.borrow(),
      [Renewal::Replace, Renewal::Keep, Renewal::Replace]
    );
    Ok(())
  }

  #[test]
  fn test_a_secret_without_a_state_file_is_an_error() -> anyhow::Result<()> {
    let setup = Setup::new()?;
    let mut step = setup.probe::<false>("key", &[], None)?;
    step.state = None;
    assert!(matches!(
      step.run_at(&setup.context, at(0)?),
      Err(CrylError::Validation(_))
    ));

    let context = DiskContext::default().with_state(Some(setup.state()));
    step.run_at(&context, at(0)?)?;
    assert_eq!(setup.state_of("key")?, Some(1));
    Ok(())
  }

  #[test]
  fn test_a_listing_names_what_a_secret_is_made_from() {
    let list = DirectoryListing::List(vec!["a".into(), "b".into()]);
    assert_eq!(
      Inputs::of(&list),
      Inputs::Files(vec!["a".into(), "b".into()])
    );
    assert_eq!(Inputs::of(&DirectoryListing::Deep), Inputs::Everything);
    assert_eq!(Inputs::of(&DirectoryListing::Flat), Inputs::Everything);
  }
}
