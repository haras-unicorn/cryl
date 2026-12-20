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

/// The state file of the specification is where the run starts, so the steps
/// in other working directories share it, and what is made in one from a
/// secret in another follows the secret
#[test]
fn test_the_state_of_the_specification_is_where_the_run_starts()
-> anyhow::Result<()> {
  let workspace = Workspace::new()?;
  let spec = spec(
    &workspace,
    json!([
      key("key"),
      { "step": "working-directory", "path": "sub" },
      {
        "step": "json",
        "name": "made.json",
        "value": { "key": "<<cryl:file:../key>>" }
      }
    ]),
  )?;
  workspace.run(&spec).assert().success();

  assert!(!workspace.work("sub/state.toml").exists());
  assert_eq!(version(&read_state(&workspace)?, "sub/made.json"), Some(1));

  workspace
    .cryl()
    .args(["leak", "state.toml", "key"])
    .assert()
    .success();
  workspace.run(&spec).assert().success();

  let made: serde_json::Value =
    serde_json::from_str(&workspace.read("sub/made.json")?)?;
  assert_eq!(made["key"], workspace.read("key")?);
  assert_eq!(version(&read_state(&workspace)?, "sub/made.json"), Some(2));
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

/// A copy of a secret in the working directory follows the secret, so what is
/// made from the copy is made again when the secret is
#[test]
fn test_a_copy_does_not_launder_a_secret() -> anyhow::Result<()> {
  let workspace = Workspace::new()?;
  let spec = spec(
    &workspace,
    json!([
      key("key"),
      {
        "step": "copy",
        "direction": "import",
        "path": ".",
        "listing": { "type": "map", "value": { "copy": "key" } }
      },
      {
        "step": "mustache",
        "name": "rendered",
        "template": "{{{copy}}}",
        "listing": { "type": "map", "value": { "copy": "copy" } }
      }
    ]),
  )?;
  workspace.run(&spec).assert().success();
  workspace.run(&spec).assert().success();
  let first = workspace.read("key")?;
  assert_eq!(workspace.read("rendered")?, first);
  assert_eq!(version(&read_state(&workspace)?, "rendered"), Some(1));

  workspace
    .cryl()
    .args(["leak", "state.toml", "copy"])
    .assert()
    .failure();
  workspace
    .cryl()
    .args(["leak", "state.toml", "key"])
    .assert()
    .success();
  workspace.run(&spec).assert().success();

  let second = workspace.read("key")?;
  assert_ne!(second, first);
  assert_eq!(workspace.read("rendered")?, second);
  assert_eq!(version(&read_state(&workspace)?, "rendered"), Some(2));
  Ok(())
}

/// A step that lists files deeply is made again when a secret shows up in
/// its listing or goes from it. The listing has the state file in it, so the
/// step also makes what it made from it again once it is written down, which
/// leaves out the step itself.
#[test]
fn test_a_deep_listing_follows_the_secrets_in_it() -> anyhow::Result<()> {
  let workspace = Workspace::new()?;
  let env = json!({
    "step": "env",
    "name": "out/.env",
    "variables": { "type": "deep" }
  });
  let names = || -> anyhow::Result<Vec<String>> {
    let env = workspace.read("out/.env")?;
    Ok(
      env
        .lines()
        .filter_map(|line| line.split('=').next())
        .map(str::to_string)
        .collect(),
    )
  };
  let run = |keys: &[&str]| -> anyhow::Result<()> {
    let mut steps = keys.iter().map(|name| key(name)).collect::<Vec<_>>();
    steps.push(env.clone());
    let spec = spec(&workspace, json!(steps))?;
    workspace.run(&spec).assert().success();
    Ok(())
  };

  run(&["a"])?;
  assert_eq!(names()?, ["A", "STATE.TOML"]);

  run(&["a", "b"])?;
  assert!(names()?.contains(&"B".to_string()));
  run(&["a", "b"])?;
  assert_eq!(version(&read_state(&workspace)?, "out/.env"), Some(2));

  std::fs::remove_file(workspace.work("b"))?;
  run(&["a"])?;
  assert!(!names()?.contains(&"B".to_string()));
  assert_eq!(version(&read_state(&workspace)?, "out/.env"), Some(3));
  Ok(())
}

/// A step made from the state file has the state as it ends, with an entry
/// for the step itself and for the steps after it, and not the one it read
/// before it was written down
#[test]
fn test_a_step_made_from_the_state_has_itself_in_it() -> anyhow::Result<()> {
  let workspace = Workspace::new()?;
  let spec = spec(
    &workspace,
    json!([
      key("key"),
      {
        "step": "mustache",
        "name": "copy-of-state",
        "template": "{{{state}}}",
        "listing": { "type": "map", "value": { "state": "state.toml" } }
      },
      {
        "step": "mustache",
        "name": "copy-of-copy",
        "template": "{{{copy}}}",
        "listing": { "type": "map", "value": { "copy": "copy-of-state" } }
      },
      key("later")
    ]),
  )?;

  for _ in 0..2 {
    workspace.run(&spec).assert().success();

    let copy: toml::Table = workspace.read("copy-of-state")?.parse()?;
    assert!(version(&copy, "copy-of-state").is_some());
    assert!(version(&copy, "later").is_some());
    let state = workspace.read("state.toml")?;
    assert_eq!(workspace.read("copy-of-state")?, state);
    assert_eq!(workspace.read("copy-of-copy")?, state);
  }
  Ok(())
}

/// A step made from the state file in another working directory than the
/// run started in has the state as it ends too
#[test]
fn test_a_step_made_from_the_state_settles_where_it_ran() -> anyhow::Result<()>
{
  let workspace = Workspace::new()?;
  let spec = spec(
    &workspace,
    json!([
      key("key"),
      { "step": "working-directory", "path": "sub" },
      {
        "step": "json",
        "name": "with-state.json",
        "value": { "state": "<<cryl:file:../state.toml>>" }
      }
    ]),
  )?;

  workspace.run(&spec).assert().success();

  let made: serde_json::Value =
    serde_json::from_str(&workspace.read("sub/with-state.json")?)?;
  let state = workspace.read("state.toml")?;
  assert!(state.contains("sub/with-state.json"));
  assert_eq!(made["state"], state);
  Ok(())
}

/// A chain of certificates stays as it is from run to run, even though every
/// certificate a CA signs writes its serial number file
#[test]
fn test_certificates_stay_from_run_to_run() -> anyhow::Result<()> {
  let workspace = Workspace::new()?;
  let leaf = |name: &str| {
    json!({
      "step": "tls-leaf",
      "common_name": name,
      "organization": "Org",
      "algorithm": "ec-p384",
      "config": format!("{name}.conf"),
      "request_config": format!("{name}.req.conf"),
      "request": format!("{name}.csr"),
      "private": format!("{name}.key"),
      "public": format!("{name}.crt"),
      "ca_private": "ca.key",
      "ca_public": "ca.crt",
      "serial": "ca.srl",
      "sans": [format!("{name}.example")]
    })
  };
  let spec = spec(
    &workspace,
    json!([
      {
        "step": "tls-root",
        "common_name": "Root",
        "organization": "Org",
        "algorithm": "ec-p384",
        "config": "ca.conf",
        "private": "ca.key",
        "public": "ca.crt"
      },
      leaf("one"),
      leaf("two")
    ]),
  )?;

  workspace.run(&spec).assert().success();
  let certificates = || -> anyhow::Result<[String; 2]> {
    Ok([workspace.read("one.crt")?, workspace.read("two.crt")?])
  };
  let first = certificates()?;
  workspace.run(&spec).assert().success();
  workspace.run(&spec).assert().success();

  assert_eq!(certificates()?, first);
  let state = read_state(&workspace)?;
  assert_eq!(version(&state, "one.key"), Some(1));
  assert_eq!(version(&state, "two.key"), Some(1));
  assert_eq!(state["files"]["ca.crt"]["part_of"].as_str(), Some("ca.key"));
  workspace
    .cryl()
    .args(["leak", "state.toml", "ca.crt"])
    .assert()
    .failure();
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
