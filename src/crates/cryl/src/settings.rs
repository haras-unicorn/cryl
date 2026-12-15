//! The settings of a run, merged from the defaults, the environment and the
//! command line, the last one winning

use std::collections::{HashMap, HashSet};

use clap::parser::ValueSource;
use clap::{ArgAction, ArgMatches, Args};
use cryl::prelude::*;
use serde::{Deserialize, Serialize};
use serde_json::{Map, Value};

/// Environment variables that start with this and `__` set settings, named by
/// what follows: `CRYL__MAX_STEPS` sets `max_steps`. Names with a single
/// underscore, like the `CRYL_INTERNAL_` ones that are cryl's own, are never
/// settings.
const ENVIRONMENT_PREFIX: &str = "CRYL";

/// What separates the prefix from the name of a setting
const ENVIRONMENT_SEPARATOR: &str = "__";

/// The settings that are lists. The environment separates their items with
/// commas.
const LISTS: [&str; 4] = ["ro_binds", "binds", "tools", "env"];

const DEFAULT_MAX_STEPS: usize = 1024;

const DEFAULT_MAX_SPECIFICATION_SIZE: usize = 1_048_576;

const DEFAULT_LOG: &str = "warn";

/// The settings of a run. The same struct is the command line, the merged
/// result and what the sandbox is handed, so a setting is declared once.
///
/// A boolean setting takes `--name`, which turns it on, or `--name=false`,
/// which turns it off, so the command line can undo what the environment set.
#[derive(Args, Debug, Clone, Serialize, Deserialize)]
#[serde(default)]
pub struct Settings {
  /// Skip the steps that send anything out of the working directory
  #[arg(long, action = ArgAction::Set, num_args = 0..=1, require_equals = true, default_missing_value = "true", default_value_t = false)]
  pub dry_run: bool,

  /// Allow the script step
  #[arg(long, action = ArgAction::Set, num_args = 0..=1, require_equals = true, default_missing_value = "true", default_value_t = false)]
  pub allow_script: bool,

  /// What to log to stderr, as JSON lines: a level like `info` or `debug`, or
  /// filters like `cryl=debug,warn`
  #[arg(long, default_value = DEFAULT_LOG)]
  pub log: String,

  /// Maximum allowed steps
  #[arg(long, default_value_t = DEFAULT_MAX_STEPS)]
  pub max_steps: usize,

  /// Maximum allowed specification size in bytes
  #[arg(long, default_value_t = DEFAULT_MAX_SPECIFICATION_SIZE)]
  pub max_specification_size: usize,

  /// Run envsubst on the specification before running (only in `${foo}` format)
  #[arg(long, action = ArgAction::Set, num_args = 0..=1, require_equals = true, default_missing_value = "true", default_value_t = false)]
  pub envsubst: bool,

  /// Don't use sandbox while running
  #[arg(long, action = ArgAction::Set, num_args = 0..=1, require_equals = true, default_missing_value = "true", default_value_t = false)]
  pub nosandbox: bool,

  /// Where the sandbox has the root of every run, in memory. It must be on a
  /// `tmpfs` or a `ramfs`, and a `tmpfs` mounted with `noswap` keeps secrets
  /// off the disk. Without it, that is `cryl` in `$XDG_RUNTIME_DIR`.
  #[arg(long)]
  pub runtime_dir: Option<String>,

  /// Additional read-only bind mounts for bubblewrap
  /// Format: `<source>,<source>:<target>,...`
  #[arg(long, value_delimiter = ',')]
  pub ro_binds: Vec<String>,

  /// Additional bind mounts for bubblewrap
  /// Format: `<source>,<source>:<target>,...`
  #[arg(long, value_delimiter = ',')]
  pub binds: Vec<String>,

  /// Additional tool binaries for bubblewrap PATH
  #[arg(long, value_delimiter = ',')]
  pub tools: Vec<String>,

  /// Environment variables to pass through
  #[arg(long, value_delimiter = ',')]
  pub env: Vec<String>,

  /// Allow network while running
  #[arg(long, action = ArgAction::Set, num_args = 0..=1, require_equals = true, default_missing_value = "true", default_value_t = false)]
  pub allow_net: bool,
}

/// The settings the user typed on the command line, and only those. The
/// parsed [`Settings`] also hold the defaults of the settings they left out,
/// and those must not override what the environment sets.
#[derive(Debug, Default)]
pub struct Given(Map<String, Value>);

impl Default for Settings {
  fn default() -> Self {
    Self {
      dry_run: false,
      allow_script: false,
      log: String::from(DEFAULT_LOG),
      max_steps: DEFAULT_MAX_STEPS,
      max_specification_size: DEFAULT_MAX_SPECIFICATION_SIZE,
      envsubst: false,
      nosandbox: false,
      runtime_dir: None,
      ro_binds: Vec::new(),
      binds: Vec::new(),
      tools: Vec::new(),
      env: Vec::new(),
      allow_net: false,
    }
  }
}

impl Settings {
  /// Merge the defaults, the environment of this process and `given`
  pub fn resolve(given: &Given) -> CrylResult<Self> {
    Self::merge(given, None)
  }

  /// Merge the defaults, `environment` instead of the environment of this
  /// process when there is one, and `given`
  fn merge(
    given: &Given,
    environment: Option<HashMap<String, String>>,
  ) -> CrylResult<Self> {
    let environment = LISTS.iter().fold(
      config::Environment::with_prefix(ENVIRONMENT_PREFIX)
        .separator(ENVIRONMENT_SEPARATOR)
        .try_parsing(true)
        .ignore_empty(true)
        .list_separator(",")
        .source(environment),
      |environment, list| environment.with_list_parse_key(list),
    );
    let given = serde_json::to_string(&given.0)?;
    config::Config::builder()
      .add_source(environment)
      .add_source(config::File::from_str(&given, config::FileFormat::Json))
      .build()
      .map_err(invalid)?
      .try_deserialize()
      .map_err(invalid)
  }
}

impl Given {
  /// The settings of `settings` that `matches`, the matches of the command
  /// they were parsed from, say came from the command line
  pub fn new(settings: &Settings, matches: &ArgMatches) -> CrylResult<Self> {
    let Value::Object(mut all) = serde_json::to_value(settings)? else {
      return Err(CrylError::Validation(String::from(
        "The settings are not an object",
      )));
    };
    let typed = matches
      .ids()
      .map(|id| id.as_str())
      .filter(|id| matches.value_source(id) == Some(ValueSource::CommandLine))
      .collect::<HashSet<_>>();
    all.retain(|name, _| typed.contains(name.as_str()));
    Ok(Self(all))
  }
}

fn invalid(error: config::ConfigError) -> CrylError {
  CrylError::Validation(format!("Invalid settings: {error}"))
}

#[cfg(test)]
mod tests {
  use super::*;
  use crate::cli::{Cli, Commands};
  use clap::{CommandFactory, FromArgMatches};

  fn environment(pairs: &[(&str, &str)]) -> Option<HashMap<String, String>> {
    Some(
      pairs
        .iter()
        .map(|(name, value)| (name.to_string(), value.to_string()))
        .collect(),
    )
  }

  /// What `cryl path spec.json <flags>` gives
  fn given(flags: &[&str]) -> anyhow::Result<Given> {
    let arguments = ["cryl", "path", "spec.json"].iter().chain(flags);
    let matches = Cli::command().try_get_matches_from(arguments)?;
    let Commands::Path { settings, .. } =
      Cli::from_arg_matches(&matches)?.command
    else {
      anyhow::bail!("expected the path command");
    };
    let Some((_, matches)) = matches.subcommand() else {
      anyhow::bail!("expected a subcommand");
    };
    Ok(Given::new(&settings, matches)?)
  }

  #[test]
  fn test_defaults() -> anyhow::Result<()> {
    let settings = Settings::merge(&given(&[])?, environment(&[]))?;
    assert!(!settings.dry_run);
    assert_eq!(settings.log, "warn");
    assert_eq!(settings.max_steps, 1024);
    assert_eq!(settings.max_specification_size, 1_048_576);
    assert!(settings.binds.is_empty());
    assert_eq!(settings.runtime_dir, None);
    Ok(())
  }

  #[test]
  fn test_runtime_dir_is_a_setting() -> anyhow::Result<()> {
    let settings = Settings::merge(
      &given(&[])?,
      environment(&[("CRYL__RUNTIME_DIR", "/run/cryl")]),
    )?;
    assert_eq!(settings.runtime_dir.as_deref(), Some("/run/cryl"));

    let settings = Settings::merge(
      &given(&["--runtime-dir=/other"])?,
      environment(&[("CRYL__RUNTIME_DIR", "/run/cryl")]),
    )?;
    assert_eq!(settings.runtime_dir.as_deref(), Some("/other"));
    Ok(())
  }

  #[test]
  fn test_only_typed_settings_are_given() -> anyhow::Result<()> {
    let given = given(&["--max-steps=3", "--dry-run", "--binds=/a,/b"])?;
    let mut names = given.0.keys().map(String::as_str).collect::<Vec<_>>();
    names.sort_unstable();
    assert_eq!(names, ["binds", "dry_run", "max_steps"]);
    Ok(())
  }

  #[test]
  fn test_environment_sets_settings() -> anyhow::Result<()> {
    let settings = Settings::merge(
      &given(&[])?,
      environment(&[
        ("CRYL__DRY_RUN", "true"),
        ("CRYL__MAX_STEPS", "7"),
        ("CRYL__BINDS", "/a,/b:/c"),
        ("CRYL__ENV", "ONE"),
        ("CRYL__LOG", "cryl=debug,warn"),
      ]),
    )?;
    assert_eq!(settings.log, "cryl=debug,warn");
    assert!(settings.dry_run);
    assert_eq!(settings.max_steps, 7);
    assert_eq!(settings.binds, ["/a", "/b:/c"]);
    assert_eq!(settings.env, ["ONE"]);
    Ok(())
  }

  #[test]
  fn test_command_line_wins_over_the_environment() -> anyhow::Result<()> {
    let settings = Settings::merge(
      &given(&["--max-steps=3", "--binds=/flag"])?,
      environment(&[("CRYL__MAX_STEPS", "7"), ("CRYL__BINDS", "/env")]),
    )?;
    assert_eq!(settings.max_steps, 3);
    assert_eq!(settings.binds, ["/flag"]);
    Ok(())
  }

  #[test]
  fn test_command_line_can_turn_a_setting_off() -> anyhow::Result<()> {
    let environment = environment(&[("CRYL__DRY_RUN", "true")]);
    let settings = Settings::merge(&given(&[])?, environment.clone())?;
    assert!(settings.dry_run);

    let settings = Settings::merge(&given(&["--dry-run=false"])?, environment)?;
    assert!(!settings.dry_run);
    Ok(())
  }

  #[test]
  fn test_settings_left_out_keep_the_environment() -> anyhow::Result<()> {
    let settings = Settings::merge(
      &given(&["--dry-run"])?,
      environment(&[("CRYL__MAX_STEPS", "7"), ("CRYL__ALLOW_SCRIPT", "true")]),
    )?;
    assert!(settings.dry_run);
    assert!(settings.allow_script);
    assert_eq!(settings.max_steps, 7);
    Ok(())
  }

  #[test]
  fn test_other_names_are_not_settings() -> anyhow::Result<()> {
    let settings = Settings::merge(
      &given(&[])?,
      environment(&[
        ("CRYL_INTERNAL_HANDOFF", "{}"),
        ("CRYL_MAX_STEPS", "2"),
        ("CRYL__SOMETHING_ELSE", "1"),
        ("OTHER__MAX_STEPS", "2"),
      ]),
    )?;
    assert_eq!(settings.max_steps, 1024);
    Ok(())
  }

  #[test]
  fn test_invalid_value_is_refused() -> anyhow::Result<()> {
    let result = Settings::merge(
      &given(&[])?,
      environment(&[("CRYL__MAX_STEPS", "many")]),
    );
    assert!(matches!(result, Err(CrylError::Validation(_))));
    Ok(())
  }
}
