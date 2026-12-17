//! End-to-end tests of the `sops` step: what it encrypts, another run decrypts

mod common;

use common::Workspace;
use predicates::str::contains;
use serde_json::{Value, json};

/// Make an age key, collect a secret in a SOPS file, and then, in a new
/// working directory with only the private key and the encrypted file copied
/// into it, decrypt the secret into `restored/restored`
fn round_trip() -> Vec<Value> {
  vec![
    json!({ "step": "age-key", "public": "age.pub", "private": "age" }),
    json!({ "step": "text", "name": "secret", "text": "kept safe" }),
    json!({
      "step": "sops",
      "direction": "export",
      "keys": ["age.pub"],
      "public": "secrets.enc.yaml",
      "private": "secrets.yaml",
      "secrets": { "type": "map", "value": { "SECRET": "secret" } }
    }),
    json!({ "step": "working-directory", "path": "restored" }),
    json!({
      "step": "copy",
      "direction": "import",
      "path": "..",
      "listing": {
        "type": "list",
        "value": ["age", "secrets.enc.yaml"]
      }
    }),
    json!({
      "step": "sops",
      "direction": "import",
      "keys": ["age"],
      "public": "secrets.enc.yaml",
      "secrets": { "type": "map", "value": { "SECRET": "restored" } }
    }),
  ]
}

/// Whatever was encrypted can be decrypted in another run, outside the sandbox
#[test]
fn test_sops_round_trip() -> anyhow::Result<()> {
  let workspace = Workspace::new()?;
  let spec = workspace.spec(json!(round_trip()))?;

  workspace.run(&spec).assert().success();

  assert_eq!(workspace.read("restored/restored")?, "kept safe");
  Ok(())
}

/// Whatever was encrypted can be decrypted in another run, in the sandbox
#[test]
fn test_sops_round_trip_in_the_sandbox() -> anyhow::Result<()> {
  let workspace = Workspace::new()?;
  let outbox = workspace.outside("outbox");
  std::fs::create_dir_all(&outbox)?;
  let mut steps = round_trip();
  steps.push(json!({
    "step": "copy",
    "direction": "export",
    "path": "/out",
    "listing": { "type": "list", "value": ["restored"] }
  }));
  let spec = workspace.spec(json!(steps))?;

  workspace
    .run_sandboxed(&spec)
    .arg("--binds")
    .arg(format!("{}:/out", outbox.display()))
    .assert()
    .success();

  assert_eq!(
    std::fs::read_to_string(outbox.join("restored"))?,
    "kept safe"
  );
  Ok(())
}

/// On the first run there is no SOPS file yet, and `allow_fail` lets the run
/// go on
#[test]
fn test_sops_import_allow_fail_on_the_first_run() -> anyhow::Result<()> {
  let workspace = Workspace::new()?;
  let import = |allow_fail: bool| {
    json!({
      "step": "sops",
      "direction": "import",
      "keys": ["age"],
      "public": "secrets.enc.yaml",
      "secrets": { "type": "deep" },
      "allow_fail": allow_fail
    })
  };

  let spec = workspace.spec(json!([import(true)]))?;
  workspace.run(&spec).assert().success();

  let spec = workspace.spec(json!([import(false)]))?;
  workspace.run(&spec).assert().failure();
  Ok(())
}

/// A SOPS file that none of the keys decrypts is an error, also with
/// `allow_fail`
#[test]
fn test_sops_import_with_the_wrong_key_fails() -> anyhow::Result<()> {
  let workspace = Workspace::new()?;
  let mut steps = round_trip();
  steps.truncate(3);
  steps.push(json!({ "step": "age-key", "public": "o.pub", "private": "o" }));
  steps.push(json!({
    "step": "sops",
    "direction": "import",
    "keys": ["o"],
    "public": "secrets.enc.yaml",
    "secrets": { "type": "deep" },
    "allow_fail": true
  }));
  let spec = workspace.spec(json!(steps))?;

  workspace
    .run(&spec)
    .assert()
    .failure()
    .stderr(contains("Failed to get the data key"));

  assert!(!workspace.work("SECRET").exists());
  Ok(())
}

/// A state file kept in a SOPS file is the state of the next run: what the
/// first run made is kept, and not made again. The state in the file is the one
/// the first run ended with, so it also has the `sops` step itself.
#[test]
fn test_the_state_can_be_kept_in_sops() -> anyhow::Result<()> {
  let first = Workspace::new()?;
  let spec = first.spec_text(
    "spec.json",
    &json!({
      "state": "state.toml",
      "steps": [
        { "step": "age-key", "public": "age.pub", "private": "age" },
        { "step": "key", "name": "key" },
        {
          "step": "sops",
          "direction": "export",
          "keys": ["age.pub"],
          "public": "secrets.enc.yaml",
          "private": "secrets.yaml",
          "secrets": {
            "type": "map",
            "value": { "KEY": "key", "STATE": "state.toml" }
          }
        }
      ]
    })
    .to_string(),
  )?;
  first.run(&spec).assert().success();

  let second = Workspace::new()?;
  second.write("age", &first.read("age")?)?;
  second.write("secrets.enc.yaml", &first.read("secrets.enc.yaml")?)?;
  let spec = second.spec_text(
    "spec.json",
    &json!({
      "state": "state.toml",
      "steps": [
        {
          "step": "sops",
          "direction": "import",
          "keys": ["age"],
          "public": "secrets.enc.yaml",
          "secrets": {
            "type": "map",
            "value": { "KEY": "key", "STATE": "state.toml" }
          }
        },
        { "step": "key", "name": "key" }
      ]
    })
    .to_string(),
  )?;
  second.run(&spec).assert().success();

  assert_eq!(second.read("key")?, first.read("key")?);
  let state: toml::Table = second.read("state.toml")?.parse()?;
  assert!(state["files"]["secrets.yaml"].is_table());
  assert!(state["files"]["key"].is_table());
  Ok(())
}

/// `cryl step sops` takes the direction, and the keys as an option
#[test]
fn test_sops_step_command() -> anyhow::Result<()> {
  let workspace = Workspace::new()?;
  let mut steps = round_trip();
  steps.truncate(3);
  let spec = workspace.spec(json!(steps))?;
  workspace.run(&spec).assert().success();

  workspace
    .cryl()
    .args(["step", "sops", "import", "secrets.enc.yaml", "json", "-"])
    .args(["--keys", "age"])
    .write_stdin(r#"{ "type": "map", "value": { "SECRET": "from-command" } }"#)
    .assert()
    .success();

  assert_eq!(workspace.read("from-command")?, "kept safe");
  Ok(())
}
