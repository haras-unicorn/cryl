//! End-to-end tests of the data steps with files in them: what a `yaml` step
//! exports with placeholders, another run imports

mod common;

use common::Workspace;
use serde_json::json;

fn template() -> serde_json::Value {
  json!({
    "key": "<<cryl:file:key>>",
    "state": "<<cryl:file:state.toml>>",
    "plain": "kept"
  })
}

/// A file with the state in it has the state as it ends, the step itself and
/// the steps after it in it, and a run that changes nothing leaves it as it is
#[test]
fn test_a_data_file_can_hold_the_state() -> anyhow::Result<()> {
  let workspace = Workspace::new()?;
  let spec = workspace.spec_text(
    "spec.json",
    &json!({
      "state": "state.toml",
      "steps": [
        { "step": "key", "name": "key" },
        { "step": "yaml", "name": "out.yaml", "value": template() },
        { "step": "key", "name": "later" }
      ]
    })
    .to_string(),
  )?;

  workspace.run(&spec).assert().success();

  let out: serde_json::Value =
    serde_yaml::from_str(&workspace.read("out.yaml")?)?;
  assert_eq!(out["key"], workspace.read("key")?);
  assert_eq!(out["state"], workspace.read("state.toml")?);
  assert_eq!(out["plain"], "kept");
  let state: toml::Table = workspace.read("state.toml")?.parse()?;
  assert!(state["files"]["out.yaml"].is_table());
  assert!(state["files"]["later"].is_table());

  let before = workspace.read("out.yaml")?;
  workspace.run(&spec).assert().success();
  assert_eq!(workspace.read("out.yaml")?, before);
  Ok(())
}

/// What a data file holds is written back to the files of its placeholders in
/// another run, and what is made from them is kept
#[test]
fn test_a_data_file_can_be_imported() -> anyhow::Result<()> {
  let first = Workspace::new()?;
  let spec = first.spec_text(
    "spec.json",
    &json!({
      "state": "state.toml",
      "steps": [
        { "step": "key", "name": "key" },
        { "step": "yaml", "name": "out.yaml", "value": template() }
      ]
    })
    .to_string(),
  )?;
  first.run(&spec).assert().success();

  let second = Workspace::new()?;
  second.write("out.yaml", &first.read("out.yaml")?)?;
  let spec = second.spec_text(
    "spec.json",
    &json!({
      "state": "state.toml",
      "steps": [
        {
          "step": "yaml",
          "direction": "import",
          "name": "out.yaml",
          "value": template()
        },
        { "step": "key", "name": "key" }
      ]
    })
    .to_string(),
  )?;
  second.run(&spec).assert().success();

  assert_eq!(second.read("key")?, first.read("key")?);
  assert!(second.read("state.toml")?.contains("[files.key]"));
  Ok(())
}

/// The arguments of the other direction are an error
#[test]
fn test_a_data_file_refuses_arguments_of_the_other_direction()
-> anyhow::Result<()> {
  let workspace = Workspace::new()?;
  let spec = workspace.spec(json!([
    { "step": "json", "name": "out.json", "value": {}, "allow_fail": true }
  ]))?;

  workspace.run(&spec).assert().failure();

  assert!(!workspace.work("out.json").exists());
  Ok(())
}
