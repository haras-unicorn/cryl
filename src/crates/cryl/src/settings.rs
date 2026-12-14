//! The settings of a run, merged from the defaults, the environment and the
//! command line, the last one winning

use std::collections::HashMap;

use clap::Args;
use cryl::prelude::*;
use serde::{Deserialize, Serialize};

/// Environment variables that start with this and `_` set settings, named by
/// what follows: `CRYL_MAX_STEPS` sets `max_steps`. Names that start with
/// `CRYL_INTERNAL_` are cryl's own and are never settings.
const ENVIRONMENT_PREFIX: &str = "CRYL";

/// The settings that are lists. The environment separates their items with
/// commas.
const LISTS: [&str; 4] = ["ro_binds", "binds", "tools", "env"];

const DEFAULT_MAX_STEPS: usize = 1024;

const DEFAULT_MAX_SPECIFICATION_SIZE: usize = 1_048_576;

const DEFAULT_LOG: &str = "warn";

/// The settings the command line sets. What it leaves out stays out of the
/// merge, so the environment and the defaults decide. A flag can turn a
/// setting on but not off.
#[derive(Args, Debug, Clone, Default, Serialize)]
pub struct Flags {
  /// Skip the steps that send anything out of the working directory
  #[arg(long)]
  #[serde(skip_serializing_if = "std::ops::Not::not")]
  pub dry_run: bool,

  /// Allow the script step
  #[arg(long)]
  #[serde(skip_serializing_if = "std::ops::Not::not")]
  pub allow_script: bool,

  /// What to log to stderr, as JSON lines: a level like `info` or `debug`, or
  /// filters like `cryl=debug,warn` [default: warn]
  #[arg(long)]
  #[serde(skip_serializing_if = "Option::is_none")]
  pub log: Option<String>,

  /// Maximum allowed steps [default: 1024]
  #[arg(long)]
  #[serde(skip_serializing_if = "Option::is_none")]
  pub max_steps: Option<usize>,

  /// Maximum allowed specification size in bytes [default: 1048576]
  #[arg(long)]
  #[serde(skip_serializing_if = "Option::is_none")]
  pub max_specification_size: Option<usize>,

  /// Run envsubst on the specification before running (only in `${foo}` format)
  #[arg(long)]
  #[serde(skip_serializing_if = "std::ops::Not::not")]
  pub envsubst: bool,

  /// Don't use sandbox while running
  #[arg(long)]
  #[serde(skip_serializing_if = "std::ops::Not::not")]
  pub nosandbox: bool,

  /// Additional read-only bind mounts for bubblewrap
  /// Format: `<source>,<source>:<target>,...`
  #[arg(long, value_delimiter = ',')]
  #[serde(skip_serializing_if = "Vec::is_empty")]
  pub ro_binds: Vec<String>,

  /// Additional bind mounts for bubblewrap
  /// Format: `<source>,<source>:<target>,...`
  #[arg(long, value_delimiter = ',')]
  #[serde(skip_serializing_if = "Vec::is_empty")]
  pub binds: Vec<String>,

  /// Additional tool binaries for bubblewrap PATH
  #[arg(long, value_delimiter = ',')]
  #[serde(skip_serializing_if = "Vec::is_empty")]
  pub tools: Vec<String>,

  /// Environment variables to pass through
  #[arg(long, value_delimiter = ',')]
  #[serde(skip_serializing_if = "Vec::is_empty")]
  pub env: Vec<String>,

  /// Allow network while running
  #[arg(long)]
  #[serde(skip_serializing_if = "std::ops::Not::not")]
  pub allow_net: bool,
}

/// The settings of a run. Every setting can be set in the environment and on
/// the command line, and it is resolved once, outside the sandbox, because
/// inside it the environment is empty.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Settings {
  /// Skip the steps that send anything out of the working directory
  #[serde(default)]
  pub dry_run: bool,

  /// Allow the script step
  #[serde(default)]
  pub allow_script: bool,

  /// What to log to stderr, as a level or as filters
  #[serde(default = "default_log")]
  pub log: String,

  /// Maximum allowed steps
  #[serde(default = "default_max_steps")]
  pub max_steps: usize,

  /// Maximum allowed specification size in bytes
  #[serde(default = "default_max_specification_size")]
  pub max_specification_size: usize,

  /// Replace `$NAME` and `${NAME}` in the specification with environment
  /// variables before running
  #[serde(default)]
  pub envsubst: bool,

  /// Run the steps here and not in the sandbox
  #[serde(default)]
  pub nosandbox: bool,

  /// Read-only bind mounts of the sandbox, as `<source>` or
  /// `<source>:<target>`
  #[serde(default)]
  pub ro_binds: Vec<String>,

  /// Bind mounts of the sandbox, as `<source>` or `<source>:<target>`
  #[serde(default)]
  pub binds: Vec<String>,

  /// Tool binaries the sandbox has on its `PATH` besides cryl's own
  #[serde(default)]
  pub tools: Vec<String>,

  /// Environment variables the sandbox gets from outside
  #[serde(default)]
  pub env: Vec<String>,

  /// Whether the sandbox has the network
  #[serde(default)]
  pub allow_net: bool,
}

fn default_log() -> String {
  String::from(DEFAULT_LOG)
}

fn default_max_steps() -> usize {
  DEFAULT_MAX_STEPS
}

fn default_max_specification_size() -> usize {
  DEFAULT_MAX_SPECIFICATION_SIZE
}

impl Settings {
  /// Merge the defaults, the environment of this process and `flags`
  pub fn resolve(flags: &Flags) -> CrylResult<Self> {
    Self::merge(flags, None)
  }

  /// Merge the defaults, `environment` instead of the environment of this
  /// process when there is one, and `flags`
  fn merge(
    flags: &Flags,
    environment: Option<HashMap<String, String>>,
  ) -> CrylResult<Self> {
    let environment = LISTS.iter().fold(
      config::Environment::with_prefix(ENVIRONMENT_PREFIX)
        .try_parsing(true)
        .ignore_empty(true)
        .list_separator(",")
        .source(environment),
      |environment, list| environment.with_list_parse_key(list),
    );
    let flags = serde_json::to_string(flags)?;
    config::Config::builder()
      .add_source(environment)
      .add_source(config::File::from_str(&flags, config::FileFormat::Json))
      .build()
      .map_err(invalid)?
      .try_deserialize()
      .map_err(invalid)
  }
}

fn invalid(error: config::ConfigError) -> CrylError {
  CrylError::Validation(format!("Invalid settings: {error}"))
}

#[cfg(test)]
mod tests {
  use super::*;

  fn environment(pairs: &[(&str, &str)]) -> Option<HashMap<String, String>> {
    Some(
      pairs
        .iter()
        .map(|(name, value)| (name.to_string(), value.to_string()))
        .collect(),
    )
  }

  #[test]
  fn test_defaults() -> anyhow::Result<()> {
    let settings = Settings::merge(&Flags::default(), environment(&[]))?;
    assert!(!settings.dry_run);
    assert_eq!(settings.log, "warn");
    assert_eq!(settings.max_steps, 1024);
    assert_eq!(settings.max_specification_size, 1_048_576);
    assert!(settings.binds.is_empty());
    Ok(())
  }

  #[test]
  fn test_environment_sets_settings() -> anyhow::Result<()> {
    let settings = Settings::merge(
      &Flags::default(),
      environment(&[
        ("CRYL_DRY_RUN", "true"),
        ("CRYL_MAX_STEPS", "7"),
        ("CRYL_BINDS", "/a,/b:/c"),
        ("CRYL_ENV", "ONE"),
        ("CRYL_LOG", "cryl=debug,warn"),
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
  fn test_flags_win_over_the_environment() -> anyhow::Result<()> {
    let flags = Flags {
      max_steps: Some(3),
      binds: vec![String::from("/flag")],
      ..Flags::default()
    };
    let settings = Settings::merge(
      &flags,
      environment(&[("CRYL_MAX_STEPS", "7"), ("CRYL_BINDS", "/env")]),
    )?;
    assert_eq!(settings.max_steps, 3);
    assert_eq!(settings.binds, ["/flag"]);
    Ok(())
  }

  #[test]
  fn test_flags_leave_the_environment_alone_when_unset() -> anyhow::Result<()> {
    let settings = Settings::merge(
      &Flags::default(),
      environment(&[("CRYL_ALLOW_SCRIPT", "true")]),
    )?;
    assert!(settings.allow_script);
    Ok(())
  }

  #[test]
  fn test_internal_and_unknown_names_are_not_settings() -> anyhow::Result<()> {
    let settings = Settings::merge(
      &Flags::default(),
      environment(&[
        ("CRYL_INTERNAL_HANDOFF", "{}"),
        ("CRYL_SOMETHING_ELSE", "1"),
        ("OTHER_MAX_STEPS", "2"),
      ]),
    )?;
    assert_eq!(settings.max_steps, 1024);
    Ok(())
  }

  #[test]
  fn test_invalid_value_is_refused() {
    let result = Settings::merge(
      &Flags::default(),
      environment(&[("CRYL_MAX_STEPS", "many")]),
    );
    assert!(matches!(result, Err(CrylError::Validation(_))));
  }
}
