//! End-to-end tests of running specifications and single steps

mod common;

use common::{Workspace, spec_json};
use serde_json::json;

/// Steps run in the order the specification lists them, and a
/// `working-directory` step moves the steps after it
#[test]
fn test_steps_run_in_order() -> anyhow::Result<()> {
  let workspace = Workspace::new()?;
  common::write(&workspace.outside("inbox/imported.txt"), "imported data")?;
  let spec = workspace.spec(json!([
    {
      "step": "copy",
      "direction": "import",
      "path": workspace.outside("inbox"),
      "listing": { "type": "flat" }
    },
    { "step": "text", "name": "generated.txt", "text": "generated data" },
    { "step": "json", "name": "config.json", "value": { "name": "test" } },
    { "step": "working-directory", "path": "nested" },
    { "step": "id", "name": "my-id", "characters": 12 },
    { "step": "working-directory", "path": ".." },
    {
      "step": "copy",
      "direction": "export",
      "path": workspace.outside("outbox"),
      "listing": {
        "type": "map",
        "value": { "exported.txt": "generated.txt", "id": "nested/my-id" }
      }
    }
  ]))?;

  workspace.run(&spec).assert().success();

  assert_eq!(workspace.read("imported.txt")?, "imported data");
  assert_eq!(workspace.read("generated.txt")?, "generated data");
  let config: serde_json::Value =
    serde_json::from_str(&workspace.read("config.json")?)?;
  assert_eq!(config, json!({ "name": "test" }));
  let id = workspace.read("nested/my-id")?;
  assert_eq!(id.len(), 12);
  let outbox = |name| std::fs::read_to_string(workspace.outside(name));
  assert_eq!(outbox("outbox/exported.txt")?, "generated data");
  assert_eq!(outbox("outbox/id")?, id);
  Ok(())
}

/// TOML and YAML specifications read the same as JSON
#[test]
fn test_toml_and_yaml_specifications() -> anyhow::Result<()> {
  let workspace = Workspace::new()?;
  let toml = workspace.spec_text(
    "spec.toml",
    r#"
state = "state.toml"

[[steps]]
step = "text"
name = "from-toml.txt"
text = "toml"
"#,
  )?;
  let yaml = workspace.spec_text(
    "spec.yaml",
    r#"
state: state.yaml
steps:
  - step: text
    name: from-yaml.txt
    text: yaml
"#,
  )?;

  workspace.run(&toml).assert().success();
  workspace.run(&yaml).assert().success();

  assert_eq!(workspace.read("from-toml.txt")?, "toml");
  assert_eq!(workspace.read("from-yaml.txt")?, "yaml");
  Ok(())
}

/// A specification can come from stdin
#[test]
fn test_specification_from_stdin() -> anyhow::Result<()> {
  let workspace = Workspace::new()?;
  let spec = spec_json(json!([
    { "step": "text", "name": "hello.txt", "text": "Hello!" }
  ]));

  workspace
    .cryl()
    .args(["stdin", "json", "--nosandbox"])
    .write_stdin(spec.to_string())
    .assert()
    .success();

  assert_eq!(workspace.read("hello.txt")?, "Hello!");
  Ok(())
}

/// `--envsubst` replaces `${NAME}` with environment variables
#[test]
fn test_envsubst() -> anyhow::Result<()> {
  let workspace = Workspace::new()?;
  let spec = workspace.spec(json!([
    { "step": "text", "name": "hello.txt", "text": "Hello, ${WORLD}!" }
  ]))?;

  workspace
    .run(&spec)
    .arg("--envsubst")
    .env("WORLD", "World")
    .assert()
    .success();

  assert_eq!(workspace.read("hello.txt")?, "Hello, World!");
  Ok(())
}

/// A specification with a step that does not exist is refused before any
/// step runs
#[test]
fn test_unknown_step() -> anyhow::Result<()> {
  let workspace = Workspace::new()?;
  let spec = workspace.spec(json!([
    { "step": "text", "name": "hello.txt", "text": "Hello!" },
    { "step": "nebula", "name": "x" }
  ]))?;

  workspace.run(&spec).assert().failure();

  assert!(!workspace.work("hello.txt").exists());
  Ok(())
}

/// `cryl step` runs one step with its arguments on the command line
#[test]
fn test_step_command() -> anyhow::Result<()> {
  let workspace = Workspace::new()?;

  workspace
    .cryl()
    .args([
      "step",
      "text",
      "hello.txt",
      "Hello!",
      "--state",
      "state.toml",
    ])
    .assert()
    .success();
  workspace
    .cryl()
    .args(["step", "id", "my-id", "--characters", "20"])
    .args(["--state", "state", "--state-format", "json"])
    .assert()
    .success();

  assert_eq!(workspace.read("hello.txt")?, "Hello!");
  assert_eq!(workspace.read("my-id")?.len(), 20);
  Ok(())
}

/// `cryl step` reads a listing from stdin
#[test]
fn test_step_command_listing_from_stdin() -> anyhow::Result<()> {
  let workspace = Workspace::new()?;
  common::write(&workspace.outside("inbox/file.txt"), "content")?;

  workspace
    .cryl()
    .arg("step")
    .arg("copy")
    .arg("import")
    .arg(workspace.outside("inbox"))
    .args(["yaml", "-"])
    .write_stdin("type: map\nvalue:\n  renamed.txt: file.txt\n")
    .assert()
    .success();

  assert_eq!(workspace.read("renamed.txt")?, "content");
  Ok(())
}
