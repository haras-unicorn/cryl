//! End-to-end tests of the state: which secrets a run keeps, reissues and
//! replaces, and how `cryl leak` marks one as leaked

mod common;

use std::path::PathBuf;

use common::Workspace;
use serde_json::json;

/// A specification with the state file in the working directory, where the
/// tests look at it
fn spec(
  workspace: &Workspace,
  steps: serde_json::Value,
) -> anyhow::Result<PathBuf> {
  workspace.spec_text(
    "spec.json",
    &json!({ "state": "state.toml", "steps": steps }).to_string(),
  )
}

fn key(name: &str) -> serde_json::Value {
  json!({ "step": "key", "name": name })
}

fn rendering() -> serde_json::Value {
  json!({
    "step": "mustache",
    "name": "rendered",
    "template": "{{key}}",
    "listing": { "type": "map", "value": { "key": "key" } }
  })
}

fn read_state(workspace: &Workspace) -> anyhow::Result<toml::Table> {
  Ok(workspace.read("state.toml")?.parse()?)
}

fn version(state: &toml::Table, name: &str) -> Option<i64> {
  state.get("files")?.get(name)?.get("version")?.as_integer()
}

/// A secret that is in the state stays as it is, and its version stays
#[test]
fn test_a_secret_is_kept_between_runs() -> anyhow::Result<()> {
  let workspace = Workspace::new()?;
  let spec = spec(&workspace, json!([key("key")]))?;

  workspace.run(&spec).assert().success();
  let first = workspace.read("key")?;
  workspace.run(&spec).assert().success();

  assert_eq!(workspace.read("key")?, first);
  assert_eq!(version(&read_state(&workspace)?, "key"), Some(1));
  Ok(())
}

/// A secret that is not in the state is made and written down, even if a
/// file is there already
#[test]
fn test_a_secret_that_is_not_in_the_state_is_replaced() -> anyhow::Result<()> {
  let workspace = Workspace::new()?;
  workspace.write("key", "from before")?;
  let spec = spec(&workspace, json!([key("key")]))?;

  workspace.run(&spec).assert().success();

  assert_ne!(workspace.read("key")?, "from before");
  assert_eq!(version(&read_state(&workspace)?, "key"), Some(1));
  Ok(())
}

/// A secret that is gone is made again even if the state has it
#[test]
fn test_a_secret_that_is_gone_is_made_again() -> anyhow::Result<()> {
  let workspace = Workspace::new()?;
  let spec = spec(&workspace, json!([key("key")]))?;
  workspace.run(&spec).assert().success();

  std::fs::remove_file(workspace.work("key"))?;
  workspace.run(&spec).assert().success();

  assert_eq!(workspace.read("key")?.len(), 32);
  assert_eq!(version(&read_state(&workspace)?, "key"), Some(2));
  Ok(())
}

/// A secret that expired is made again, and gets a new expiry
#[test]
fn test_a_secret_that_expired_is_made_again() -> anyhow::Result<()> {
  let workspace = Workspace::new()?;
  let spec = spec(
    &workspace,
    json!([
      { "step": "key", "name": "key", "lifetime": "30 days" }
    ]),
  )?;
  workspace.run(&spec).assert().success();
  let first = workspace.read("key")?;
  let state = read_state(&workspace)?;
  assert!(state["files"]["key"]["expires"].is_str());

  workspace.write(
    "state.toml",
    "[files.key]\nversion = 1\nexpires = \"2020-01-01T00:00:00Z\"\n",
  )?;
  workspace.run(&spec).assert().success();

  assert_ne!(workspace.read("key")?, first);
  let state = read_state(&workspace)?;
  assert_eq!(version(&state, "key"), Some(2));
  let expires = state["files"]["key"]["expires"]
    .as_str()
    .unwrap_or_default();
  assert!(expires > "2026");
  Ok(())
}

/// `cryl leak` makes the next run replace the secret, and what is made from
/// it is made again
#[test]
fn test_a_leaked_secret_is_replaced_and_what_is_made_from_it_is_made_again()
-> anyhow::Result<()> {
  let workspace = Workspace::new()?;
  let spec = spec(&workspace, json!([key("key"), rendering()]))?;
  workspace.run(&spec).assert().success();
  let first = workspace.read("key")?;
  assert_eq!(workspace.read("rendered")?, first);

  workspace
    .cryl()
    .args(["leak", "state.toml", "./key"])
    .assert()
    .success();
  assert_eq!(
    read_state(&workspace)?["files"]["key"]["leaked"].as_bool(),
    Some(true)
  );
  workspace.run(&spec).assert().success();

  let second = workspace.read("key")?;
  assert_ne!(second, first);
  assert_eq!(workspace.read("rendered")?, second);
  let state = read_state(&workspace)?;
  assert_eq!(version(&state, "key"), Some(2));
  assert_eq!(version(&state, "rendered"), Some(2));
  assert!(state["files"]["key"].get("leaked").is_none());

  workspace.run(&spec).assert().success();
  assert_eq!(workspace.read("key")?, second);
  Ok(())
}

/// Only what is made from a secret that changed is made again
#[test]
fn test_a_secret_that_nothing_changed_for_is_kept() -> anyhow::Result<()> {
  let workspace = Workspace::new()?;
  let spec = spec(&workspace, json!([key("key"), key("other"), rendering()]))?;
  workspace.run(&spec).assert().success();
  let other = workspace.read("other")?;

  workspace
    .cryl()
    .args(["leak", "state.toml", "key"])
    .assert()
    .success();
  workspace.run(&spec).assert().success();

  assert_eq!(workspace.read("other")?, other);
  assert_eq!(version(&read_state(&workspace)?, "other"), Some(1));
  Ok(())
}

/// `cryl leak` refuses a secret the state does not know, and a missing state
#[test]
fn test_leaking_what_the_state_does_not_know_fails() -> anyhow::Result<()> {
  let workspace = Workspace::new()?;
  workspace
    .cryl()
    .args(["leak", "state.toml", "key"])
    .assert()
    .failure();
  assert!(!workspace.work("state.toml").exists());

  let spec = spec(&workspace, json!([key("key")]))?;
  workspace.run(&spec).assert().success();
  workspace
    .cryl()
    .args(["leak", "state.toml", "nope"])
    .assert()
    .failure();
  Ok(())
}

/// The state is imported before the steps and exported after them like any
/// other file, so it lasts between runs of an empty working directory
#[test]
fn test_the_state_is_imported_and_exported() -> anyhow::Result<()> {
  let workspace = Workspace::new()?;
  let store = workspace.outside("store");
  let spec = spec(
    &workspace,
    json!([
      {
        "step": "copy",
        "direction": "import",
        "path": store,
        "listing": { "type": "flat" }
      },
      key("key"),
      {
        "step": "copy",
        "direction": "export",
        "path": store,
        "listing": { "type": "list", "value": ["key", "state.toml"] }
      }
    ]),
  )?;
  std::fs::create_dir(&store)?;

  workspace.run(&spec).assert().success();
  let first = workspace.read("key")?;
  std::fs::remove_file(workspace.work("key"))?;
  std::fs::remove_file(workspace.work("state.toml"))?;
  workspace.run(&spec).assert().success();

  assert_eq!(workspace.read("key")?, first);
  assert_eq!(version(&read_state(&workspace)?, "key"), Some(1));
  Ok(())
}

/// A step's own state file wins over the one of the specification, and a
/// state file has the format its extension says or the one it is given
#[test]
fn test_a_step_has_its_own_state_file() -> anyhow::Result<()> {
  let workspace = Workspace::new()?;
  let spec = spec(
    &workspace,
    json!([
      key("default"),
      { "step": "key", "name": "own", "state": "own.yaml" },
      {
        "step": "key",
        "name": "spelled",
        "state": { "path": "spelled-state", "format": "json" }
      }
    ]),
  )?;

  workspace.run(&spec).assert().success();

  assert!(workspace.read("state.toml")?.contains("[files.default]"));
  assert!(!workspace.read("state.toml")?.contains("own"));
  assert!(workspace.read("own.yaml")?.contains("version: 1"));
  let spelled: serde_json::Value =
    serde_json::from_str(&workspace.read("spelled-state")?)?;
  assert_eq!(spelled["files"]["spelled"]["version"], 1);
  Ok(())
}

/// A secret is named in the state relative to the state file
#[test]
fn test_secrets_are_named_relative_to_the_state_file() -> anyhow::Result<()> {
  let workspace = Workspace::new()?;
  let spec = spec(
    &workspace,
    json!([
      { "step": "key", "name": "a/b/key", "state": "a/state.toml" },
      { "step": "key", "name": "key", "state": "a/state.toml" }
    ]),
  )?;

  workspace.run(&spec).assert().success();

  let state: toml::Table = workspace.read("a/state.toml")?.parse()?;
  assert_eq!(version(&state, "b/key"), Some(1));
  assert_eq!(version(&state, "../key"), Some(1));
  Ok(())
}

/// A step that makes a secret needs a state file from somewhere
#[test]
fn test_a_step_without_a_state_file_is_refused() -> anyhow::Result<()> {
  let workspace = Workspace::new()?;
  let spec = workspace
    .spec_text("spec.json", &json!({ "steps": [key("key")] }).to_string())?;

  workspace
    .run(&spec)
    .assert()
    .failure()
    .stderr(predicates::str::contains("has no state file"));

  assert!(!workspace.work("key").exists());
  Ok(())
}

/// A lifetime is written the way people write it, and only that
#[test]
fn test_lifetimes_are_checked() -> anyhow::Result<()> {
  let workspace = Workspace::new()?;
  for lifetime in ["30d", "1 year 6 months", "2h 30m"] {
    let spec = spec(
      &workspace,
      json!([
        { "step": "key", "name": "key", "lifetime": lifetime }
      ]),
    )?;
    workspace.run(&spec).assert().success();
  }
  let spec = spec(
    &workspace,
    json!([
      { "step": "key", "name": "key", "lifetime": "soon" }
    ]),
  )?;
  workspace.run(&spec).assert().failure();
  Ok(())
}

/// `cryl step` takes the state and the lifetime as options
#[test]
fn test_the_step_command_takes_a_state_and_a_lifetime() -> anyhow::Result<()> {
  let workspace = Workspace::new()?;
  let run = || {
    workspace
      .cryl()
      .args(["step", "key", "key", "--state", "state.toml"])
      .args(["--lifetime", "1 day"])
      .assert()
      .success();
  };

  run();
  let first = workspace.read("key")?;
  run();

  assert_eq!(workspace.read("key")?, first);
  let state = read_state(&workspace)?;
  assert!(state["files"]["key"]["expires"].is_str());
  workspace
    .cryl()
    .args(["step", "key", "key", "--state-format", "json"])
    .assert()
    .failure();
  Ok(())
}
