//! Steps that make secrets, and what keeps track of them: [`Tracked`] reads
//! the state around such a step, tells it whether to keep, reissue or
//! replace its secret, and writes down what the step read and wrote while it
//! made it.

use std::collections::BTreeSet;
use std::path::{Path, PathBuf};

use jiff::Timestamp;

use crate::common::Step;
use crate::common::{
  Context, CrylError, CrylResult, Format, Lifetime, Recorded, RecordedListing,
  Recorder, Renewal, STATE_INPUT, State, StateFile, key_of,
};

/// A step that makes a secret: a file the state keeps track of. It is made
/// when it is not in the state, when it expired or leaked, and when a file
/// it is made from changed.
///
/// What the secret is made from is what the step reads through its context
/// while it makes it, so a step never names it. The other files it writes,
/// like a public key, are part of the secret.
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

  /// Whether the step is made from files the state does not keep track of
  /// too, like every file of the working directory, so that it can never tell
  /// from the state that it is up to date. It is treated as one that depends on
  /// the state file, and made again at the end of every run, see
  /// [`Secret::settle`].
  const COMPOSITE: bool = false;

  /// Make the step from its arguments
  fn new(arguments: Self::Arguments) -> Self;

  /// The file the state keeps track of: the secret itself, and not what is
  /// made with it, like a public key
  fn secret(&self) -> PathBuf;

  /// Whether the secret that is kept is no longer what the step would make,
  /// in a way the state cannot tell, because it is in the secret itself. For
  /// example, an encrypted file made for other recipients than the ones the
  /// step has now. The secret is made again when it is.
  ///
  /// By default the state is right, and nothing is outdated. It is asked only
  /// when the state says to keep the secret, and it reads through the plain
  /// context, so what it reads is not written down as what the secret is made
  /// from. What [`Secret::make`] reads then is.
  fn outdated<C: Context>(&self, _context: &C) -> CrylResult<bool> {
    Ok(false)
  }

  /// Make the secret in the current working directory, as `renewal` says. A
  /// step without a key never gets [`Renewal::Reissue`].
  fn make<C: Context>(&self, context: &C, renewal: Renewal) -> CrylResult<()>;

  /// Write again what the step made from the state file, now that the state
  /// is as it ends.
  ///
  /// The state changes whenever a step writes itself down, and it does not
  /// keep track of itself, so a secret made from it, or from a secret that is,
  /// can only have the state of the time it was made. [`Tracked`] calls this
  /// after all the steps of a run ran, for every secret that depends on the
  /// state file, also when it was kept. Writing does not change the state,
  /// so once is enough.
  ///
  /// By default the secret is made again, which is right for a step that
  /// makes the same from the same files. A step that would make something
  /// else every time, like an encrypted file, checks first.
  fn settle<C: Context>(&self, context: &C) -> CrylResult<()> {
    self.make(context, Renewal::Replace)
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

  fn settle<C: Context>(&self, context: &C) -> CrylResult<()> {
    let secret = self.secret.secret();
    let file = self.state_file(context, &secret)?;
    let place = Place::of(context, file)?;
    let key = place.key(&secret);
    let state = State::load(context, file)?;
    if !state.depends_on_state(&key) {
      return Ok(());
    }
    let own = Self::own_files(&place, &state, &secret, &key);
    tracing::info!(secret = key, "Settling the secret");
    self.secret.settle(&Recorder::new(context).excluding(own))
  }
}

/// Where the files of a run are for one state file: what the state calls a
/// file, and where the file the state calls something is
struct Place {
  working_directory: PathBuf,
  state: PathBuf,
}

impl Place {
  fn of<C: Context>(context: &C, file: &StateFile) -> CrylResult<Self> {
    Ok(Self {
      working_directory: context.current_directory()?,
      state: file.path().to_path_buf(),
    })
  }
}

impl<S: Secret> Tracked<S> {
  fn run_at<C: Context>(&self, context: &C, now: Timestamp) -> CrylResult<()> {
    let secret = self.secret.secret();
    let file = self.state_file(context, &secret)?;
    let place = Place::of(context, file)?;
    let key = place.key(&secret);
    let mut state = State::load(context, file)?;

    let renewal = self.renewal(context, &place, &state, &key, now)?;
    tracing::info!(secret = key, renewal = ?renewal, "Making the secret");
    let own = Self::own_files(&place, &state, &secret, &key);
    let recorder = Recorder::new(context).excluding(own);
    self.secret.make(&recorder, renewal)?;
    let recorded = recorder.finish();

    self.write_down(context, file, &place, &mut state, renewal, &recorded, now)
  }

  /// The secret and the parts of it the state knows, which the `flat` and
  /// `deep` listings of the step leave out, so that it is not made from
  /// itself
  fn own_files(
    place: &Place,
    state: &State,
    secret: &Path,
    key: &str,
  ) -> Vec<PathBuf> {
    std::iter::once(secret.to_path_buf())
      .chain(state.parts_of(key).map(|part| place.path(part)))
      .collect()
  }

  /// Write down in the state what the secret was made from and what it
  /// wrote, or only the new parts of a kept one
  #[expect(clippy::too_many_arguments, reason = "One step of `run_at`")]
  fn write_down<C: Context>(
    &self,
    context: &C,
    file: &StateFile,
    place: &Place,
    state: &mut State,
    renewal: Renewal,
    recorded: &Recorded,
    now: Timestamp,
  ) -> CrylResult<()> {
    let key = place.key(&self.secret.secret());
    let parts = recorded
      .writes
      .iter()
      .map(|path| place.key(path))
      .filter(|part| *part != key)
      .collect::<BTreeSet<_>>();
    if renewal == Renewal::Keep {
      let new = parts
        .iter()
        .filter(|part| state.entry(part).is_none())
        .collect::<Vec<_>>();
      if new.is_empty() {
        return Ok(());
      }
      for part in new {
        state.record_part(part, &key);
      }
      return state.store(context, file);
    }

    let mut inputs = Self::inputs(place, state, &key, &parts, recorded);
    let listings = recorded
      .listings
      .iter()
      .map(|(root, listing)| RecordedListing {
        root: place.key(root),
        listing: listing.clone(),
      })
      .collect::<Vec<_>>();
    let from_state = S::COMPOSITE
      || Self::reads_state(context, place, recorded, &listings)?
      || inputs.iter().any(|input| state.depends_on_state(input));
    if from_state {
      inputs.insert(STATE_INPUT.to_string());
    }
    let inputs = inputs.iter().map(String::as_str).collect::<Vec<_>>();
    state.record(&key, &inputs, &listings, self.lifetime, now)?;
    for part in &parts {
      state.record_part(part, &key);
    }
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

  /// What the state says, and also: a secret that is gone is made again,
  /// one is made again when a file it was made from is gone, a file the
  /// state keeps track of shows up in a listing it was made with, or it is
  /// outdated, and one without a key to keep can only be replaced
  fn renewal<C: Context>(
    &self,
    context: &C,
    place: &Place,
    state: &State,
    key: &str,
    now: Timestamp,
  ) -> CrylResult<Renewal> {
    if !context.is_file(&place.path(key)) {
      return Ok(Renewal::Replace);
    }
    let renewal = match state.renewal(key, now) {
      Renewal::Keep
        if Self::inputs_moved(context, place, state, key)?
          || self.secret.outdated(context)? =>
      {
        Renewal::Reissue
      }
      renewal => renewal,
    };
    Ok(match renewal {
      Renewal::Reissue if !S::KEEPS_KEY => Renewal::Replace,
      renewal => renewal,
    })
  }

  /// Whether a file the secret was made from is gone, or a file the state
  /// keeps track of that the secret was not made from shows up in a listing
  /// the secret was made with
  fn inputs_moved<C: Context>(
    context: &C,
    place: &Place,
    state: &State,
    key: &str,
  ) -> CrylResult<bool> {
    let Some(entry) = state.entry(key) else {
      return Ok(false);
    };
    let gone = entry
      .inputs
      .keys()
      .filter(|input| *input != STATE_INPUT)
      .any(|input| !context.is_file(&place.path(input)));
    if gone {
      return Ok(true);
    }
    for recorded in &entry.listings {
      for path in Self::listed_paths(context, place, recorded)? {
        let listed = place.key(&path);
        let new = state.entry(&listed).is_some()
          && state.owner(&listed) != key
          && !entry.inputs.contains_key(&listed)
          && context.is_file(&path);
        if new {
          return Ok(true);
        }
      }
    }
    Ok(false)
  }

  /// Whether the step read the state file, or the state file is in a listing
  /// it was made with
  fn reads_state<C: Context>(
    context: &C,
    place: &Place,
    recorded: &Recorded,
    listings: &[RecordedListing],
  ) -> CrylResult<bool> {
    let own = place.key(&place.state);
    if recorded.reads.iter().any(|path| place.key(path) == own) {
      return Ok(true);
    }
    for listing in listings {
      let listed = Self::listed_paths(context, place, listing)?;
      if listed.iter().any(|path| place.key(path) == own) {
        return Ok(true);
      }
    }
    Ok(false)
  }

  /// The paths a recorded listing lists now
  fn listed_paths<C: Context>(
    context: &C,
    place: &Place,
    recorded: &RecordedListing,
  ) -> CrylResult<Vec<PathBuf>> {
    let root = place.path(&recorded.root);
    let walked = match recorded.listing.walks() {
      Some(depth) if context.is_dir(&root) => context.walk(&root, depth)?,
      _ => Vec::new(),
    };
    Ok(
      recorded
        .listing
        .resolve(walked)?
        .into_iter()
        .map(|listed| root.join(listed.path))
        .collect(),
    )
  }

  /// The files the secret was made from: the ones the step read that the
  /// state keeps track of, without the secret and its parts
  fn inputs(
    place: &Place,
    state: &State,
    key: &str,
    parts: &BTreeSet<String>,
    recorded: &Recorded,
  ) -> BTreeSet<String> {
    recorded
      .reads
      .iter()
      .map(|path| place.key(path))
      .filter(|input| {
        input != key && !parts.contains(input) && state.owner(input) != key
      })
      .collect()
  }
}

impl Place {
  fn key(&self, path: &Path) -> String {
    key_of(&self.working_directory, &self.state, path)
  }

  fn path(&self, key: &str) -> PathBuf {
    self.state.parent().unwrap_or(Path::new("")).join(key)
  }
}

#[cfg(test)]
mod tests {
  use std::cell::{Cell, RefCell};

  use tempfile::TempDir;

  use super::*;
  use crate::common::{Access, DirectoryListing, DiskContext};
  use jiff::SignedDuration;

  /// What a probe reads, lists and writes
  #[derive(
    Debug,
    Clone,
    Default,
    serde::Serialize,
    serde::Deserialize,
    schemars::JsonSchema,
    clap::Args,
  )]
  struct Made {
    file: PathBuf,
    #[arg(skip)]
    reads: Vec<PathBuf>,
    #[arg(skip)]
    lists: Option<PathBuf>,
    #[arg(skip)]
    parts: Vec<PathBuf>,
  }

  /// A secret that reads, lists deeply and writes what it is told to, also
  /// in a scratch directory, remembers how it was asked to make itself, and
  /// is outdated when it is told so
  #[derive(Debug)]
  struct Probe<const KEYED: bool> {
    made: Made,
    renewals: RefCell<Vec<Renewal>>,
    outdated: Cell<bool>,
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
        outdated: Cell::new(false),
      }
    }

    fn secret(&self) -> PathBuf {
      self.made.file.clone()
    }

    fn outdated<C: Context>(&self, _context: &C) -> CrylResult<bool> {
      Ok(self.outdated.get())
    }

    fn make<C: Context>(
      &self,
      context: &C,
      renewal: Renewal,
    ) -> CrylResult<()> {
      self.renewals.borrow_mut().push(renewal);
      let scratch = context.scratch()?;
      let temporary = scratch.path().join("temporary");
      context.write(&temporary, b"", Access::Private, Renewal::Replace)?;
      context.read(&temporary)?;
      for path in &self.made.reads {
        context.read(path)?;
      }
      if let Some(root) = &self.made.lists {
        context.list_in(root, &DirectoryListing::Deep, false)?;
      }
      for path in self.made.parts.iter().chain([&self.made.file]) {
        context.write(path, b"made", Access::Private, renewal)?;
      }
      Ok(())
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
      made: Made,
      lifetime: Option<&str>,
    ) -> anyhow::Result<Tracked<Probe<KEYED>>> {
      let paths = |names: Vec<PathBuf>| {
        names
          .iter()
          .map(|name| self.temp.path().join(name))
          .collect()
      };
      Ok(Tracked::new(TrackedArguments {
        step: Made {
          file: self.path(file),
          reads: paths(made.reads),
          lists: made.lists.map(|name| self.temp.path().join(name)),
          parts: paths(made.parts),
        },
        state: Some(self.state()),
        lifetime: lifetime.map(str::parse).transpose()?,
      }))
    }

    fn plain<const KEYED: bool>(
      &self,
      file: &str,
    ) -> anyhow::Result<Tracked<Probe<KEYED>>> {
      self.probe(file, Made::default(), None)
    }

    fn reading<const KEYED: bool>(
      &self,
      file: &str,
      reads: &[&str],
    ) -> anyhow::Result<Tracked<Probe<KEYED>>> {
      let reads = reads.iter().map(PathBuf::from).collect();
      self.probe(
        file,
        Made {
          reads,
          ..Made::default()
        },
        None,
      )
    }

    fn load(&self) -> anyhow::Result<State> {
      Ok(State::load(&self.context, &self.state())?)
    }

    fn version_of(&self, key: &str) -> anyhow::Result<Option<u64>> {
      Ok(self.load()?.entry(key).map(|entry| entry.version))
    }
  }

  fn at(hours: i64) -> anyhow::Result<Timestamp> {
    let start: Timestamp = "2026-01-01T00:00:00Z".parse()?;
    Ok(start.checked_add(SignedDuration::from_hours(hours))?)
  }

  fn renewals<const KEYED: bool>(step: &Tracked<Probe<KEYED>>) -> Vec<Renewal> {
    step.secret.renewals.borrow().clone()
  }

  use Renewal::{Keep, Reissue, Replace};

  #[test]
  fn test_a_secret_is_made_once_and_then_kept() -> anyhow::Result<()> {
    let setup = Setup::new()?;
    let step = setup.plain::<false>("key")?;

    step.run_at(&setup.context, at(0)?)?;
    step.run_at(&setup.context, at(1000)?)?;

    assert_eq!(renewals(&step), [Replace, Keep]);
    assert_eq!(setup.version_of("key")?, Some(1));
    Ok(())
  }

  #[test]
  fn test_a_secret_made_from_the_state_is_settled_at_the_end()
  -> anyhow::Result<()> {
    let setup = Setup::new()?;
    let key = setup.plain::<false>("key")?;
    let step = setup.reading::<false>("copy-of-state", &["state.toml"])?;
    let later = setup.reading::<false>("later", &["copy-of-state"])?;
    key.run_at(&setup.context, at(0)?)?;

    for hour in [0, 1] {
      step.run_at(&setup.context, at(hour)?)?;
      later.run_at(&setup.context, at(hour)?)?;
      for step in [&key, &step, &later] {
        step.settle(&setup.context)?;
      }
    }

    assert_eq!(renewals(&step), [Replace, Replace, Keep, Replace]);
    assert_eq!(renewals(&later), [Replace, Replace, Keep, Replace]);
    assert_eq!(renewals(&key), [Replace]);
    assert!(setup.load()?.depends_on_state("later"));
    assert!(!setup.load()?.depends_on_state("key"));
    Ok(())
  }

  #[test]
  fn test_an_outdated_secret_is_made_again() -> anyhow::Result<()> {
    let setup = Setup::new()?;
    let step = setup.plain::<true>("key")?;
    step.run_at(&setup.context, at(0)?)?;

    step.secret.outdated.set(true);
    step.run_at(&setup.context, at(1)?)?;
    step.secret.outdated.set(false);
    step.run_at(&setup.context, at(2)?)?;

    assert_eq!(renewals(&step), [Replace, Reissue, Keep]);
    assert_eq!(setup.version_of("key")?, Some(2));
    Ok(())
  }

  #[test]
  fn test_a_secret_that_is_gone_is_made_again() -> anyhow::Result<()> {
    let setup = Setup::new()?;
    let step = setup.plain::<false>("key")?;
    step.run_at(&setup.context, at(0)?)?;

    std::fs::remove_file(setup.path("key"))?;
    step.run_at(&setup.context, at(1)?)?;

    assert_eq!(renewals(&step), [Replace, Replace]);
    assert_eq!(setup.version_of("key")?, Some(2));
    Ok(())
  }

  #[test]
  fn test_an_expired_secret_with_a_key_is_reissued() -> anyhow::Result<()> {
    let setup = Setup::new()?;
    let step = setup.probe::<true>("cert", Made::default(), Some("1d"))?;

    step.run_at(&setup.context, at(0)?)?;
    step.run_at(&setup.context, at(23)?)?;
    step.run_at(&setup.context, at(24)?)?;

    assert_eq!(renewals(&step), [Replace, Keep, Reissue]);
    assert_eq!(setup.version_of("cert")?, Some(2));
    Ok(())
  }

  #[test]
  fn test_an_expired_secret_without_a_key_is_replaced() -> anyhow::Result<()> {
    let setup = Setup::new()?;
    let step = setup.probe::<false>("key", Made::default(), Some("1d"))?;

    step.run_at(&setup.context, at(0)?)?;
    step.run_at(&setup.context, at(24)?)?;

    assert_eq!(renewals(&step), [Replace, Replace]);
    Ok(())
  }

  #[test]
  fn test_a_leaked_secret_is_replaced_and_the_secrets_made_from_it_reissued()
  -> anyhow::Result<()> {
    let setup = Setup::new()?;
    let ca = setup.plain::<true>("ca")?;
    let leaf = setup.reading::<true>("leaf", &["ca"])?;
    ca.run_at(&setup.context, at(0)?)?;
    leaf.run_at(&setup.context, at(0)?)?;

    let mut state = setup.load()?;
    state.leak("ca")?;
    state.store(&setup.context, &setup.state())?;

    for hour in [1, 2] {
      ca.run_at(&setup.context, at(hour)?)?;
      leaf.run_at(&setup.context, at(hour)?)?;
    }

    assert_eq!(renewals(&ca), [Replace, Replace, Keep]);
    assert_eq!(renewals(&leaf), [Replace, Reissue, Keep]);
    Ok(())
  }

  #[test]
  fn test_what_a_secret_is_made_from_is_what_it_read() -> anyhow::Result<()> {
    let setup = Setup::new()?;
    std::fs::write(setup.path("imported"), "not kept track of")?;
    setup
      .plain::<false>("key")?
      .run_at(&setup.context, at(0)?)?;
    setup
      .reading::<false>("user", &["key", "imported"])?
      .run_at(&setup.context, at(0)?)?;

    let state = setup.load()?;
    let inputs = state.entry("user").map(|entry| entry.inputs.clone());
    assert_eq!(inputs, Some([("key".to_string(), 1)].into()));
    assert!(state.entry("temporary").is_none());
    Ok(())
  }

  #[test]
  fn test_the_other_files_a_step_writes_are_part_of_its_secret()
  -> anyhow::Result<()> {
    let setup = Setup::new()?;
    let parts = vec![PathBuf::from("key.pub")];
    let key = setup.probe::<true>(
      "key",
      Made {
        parts,
        ..Made::default()
      },
      None,
    )?;
    let user = setup.reading::<false>("user", &["key.pub"])?;
    key.run_at(&setup.context, at(0)?)?;
    user.run_at(&setup.context, at(0)?)?;
    assert_eq!(setup.load()?.owner("key.pub"), "key");

    let mut state = setup.load()?;
    assert!(state.leak("key.pub").is_err());
    state.leak("key")?;
    state.store(&setup.context, &setup.state())?;
    key.run_at(&setup.context, at(1)?)?;
    user.run_at(&setup.context, at(1)?)?;

    assert_eq!(setup.version_of("key.pub")?, Some(2));
    assert_eq!(renewals(&user), [Replace, Replace]);
    Ok(())
  }

  #[test]
  fn test_a_secret_follows_what_shows_up_in_and_goes_from_its_listing()
  -> anyhow::Result<()> {
    let setup = Setup::new()?;
    let one = setup.plain::<false>("dir/one")?;
    let two = setup.plain::<false>("dir/two")?;
    let lists = Some(PathBuf::from("dir"));
    let all = setup.probe::<false>(
      "dir/all",
      Made {
        lists,
        ..Made::default()
      },
      None,
    )?;

    one.run_at(&setup.context, at(0)?)?;
    all.run_at(&setup.context, at(0)?)?;
    all.run_at(&setup.context, at(1)?)?;
    std::fs::write(setup.path("dir/untracked"), "imported")?;
    all.run_at(&setup.context, at(2)?)?;
    two.run_at(&setup.context, at(3)?)?;
    all.run_at(&setup.context, at(3)?)?;
    all.run_at(&setup.context, at(4)?)?;
    std::fs::remove_file(setup.path("dir/two"))?;
    all.run_at(&setup.context, at(5)?)?;

    assert_eq!(
      renewals(&all),
      [Replace, Keep, Keep, Replace, Keep, Replace]
    );
    let state = setup.load()?;
    let listings = state.entry("dir/all").map(|entry| entry.listings.clone());
    assert_eq!(
      listings,
      Some(vec![RecordedListing {
        root: "dir".to_string(),
        listing: DirectoryListing::Deep,
      }])
    );
    Ok(())
  }

  #[test]
  fn test_a_secret_without_a_state_file_is_an_error() -> anyhow::Result<()> {
    let setup = Setup::new()?;
    let mut step = setup.plain::<false>("key")?;
    step.state = None;
    assert!(matches!(
      step.run_at(&setup.context, at(0)?),
      Err(CrylError::Validation(_))
    ));

    let context = DiskContext::default().with_state(Some(setup.state()));
    step.run_at(&context, at(0)?)?;
    assert_eq!(setup.version_of("key")?, Some(1));
    Ok(())
  }
}
