//! End-to-end tests of the `sops` step: what it encrypts, another run decrypts

mod common;

use common::Workspace;
use predicates::str::contains;
use serde_json::{Value, json};

/// The plain file the tests encrypt: a `yaml` file with the secret in it
fn plain_file(secret: &str) -> Value {
  json!({
    "step": "yaml",
    "name": "secrets.yaml",
    "value": { "SECRET": format!("<<cryl:file:{secret}>>") }
  })
}

/// Make an age key, put a secret in a SOPS file, and then, in a new working
/// directory with only the private key and the encrypted file copied into it,
/// decrypt the secret into `restored/restored`
fn round_trip() -> Vec<Value> {
  vec![
    json!({ "step": "age-key", "public": "age.pub", "private": "age" }),
    json!({ "step": "text", "name": "secret", "text": "kept safe" }),
    plain_file("secret"),
    json!({
      "step": "sops",
      "direction": "export",
      "keys": ["age.pub"],
      "public": "secrets.enc.yaml",
      "private": "secrets.yaml"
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
      "private": "secrets.yaml"
    }),
    json!({
      "step": "yaml",
      "direction": "import",
      "name": "secrets.yaml",
      "value": { "SECRET": "<<cryl:file:restored>>" }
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
      "private": "secrets.yaml",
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
  steps.truncate(4);
  steps.push(json!({ "step": "age-key", "public": "o.pub", "private": "o" }));
  steps.push(json!({
    "step": "sops",
    "direction": "import",
    "keys": ["o"],
    "public": "secrets.enc.yaml",
    "private": "decrypted.yaml",
    "allow_fail": true
  }));
  let spec = workspace.spec(json!(steps))?;

  workspace
    .run(&spec)
    .assert()
    .failure()
    .stderr(contains("Failed to get the data key"));

  assert!(!workspace.work("decrypted.yaml").exists());
  Ok(())
}

/// The formats come from the extensions, or from the arguments when those say
/// nothing: a `toml` file in a `json` SOPS file
#[test]
fn test_sops_formats() -> anyhow::Result<()> {
  let workspace = Workspace::new()?;
  let spec = workspace.spec(json!([
    { "step": "age-key", "public": "age.pub", "private": "age" },
    { "step": "text", "name": "secrets.toml", "text": "KEY = \"toml\"\n" },
    {
      "step": "sops",
      "direction": "export",
      "keys": ["age.pub"],
      "public": "secrets.enc",
      "public_format": "json",
      "private": "secrets.toml"
    },
    { "step": "text", "name": "secrets.toml", "text": "" },
    {
      "step": "sops",
      "direction": "import",
      "keys": ["age"],
      "public": "secrets.enc",
      "public_format": "json",
      "private": "restored.toml"
    }
  ]))?;

  workspace.run(&spec).assert().success();

  assert!(workspace.read("secrets.enc")?.contains("\"sops\""));
  assert_eq!(workspace.read("restored.toml")?, "KEY = \"toml\"\n");
  Ok(())
}

/// A state file kept in a SOPS file is the state of the next run: what the
/// first run made is kept, and not made again. The state in the file is the one
/// the first run ended with, so it also has the `sops` step itself, and a
/// second run that changes nothing leaves the SOPS file as it is.
#[test]
fn test_the_state_can_be_kept_in_sops() -> anyhow::Result<()> {
  let template = json!({
    "KEY": "<<cryl:file:key>>",
    "STATE": "<<cryl:file:state.toml>>"
  });
  let first = Workspace::new()?;
  let spec = first.spec_text(
    "spec.json",
    &json!({
      "state": "state.toml",
      "steps": [
        { "step": "age-key", "public": "age.pub", "private": "age" },
        { "step": "key", "name": "key" },
        { "step": "yaml", "name": "secrets.yaml", "value": template },
        {
          "step": "sops",
          "direction": "export",
          "keys": ["age.pub"],
          "public": "secrets.enc.yaml",
          "private": "secrets.yaml"
        }
      ]
    })
    .to_string(),
  )?;
  first.run(&spec).assert().success();

  let second = Workspace::new()?;
  second.write("age", &first.read("age")?)?;
  second.write("age.pub", &first.read("age.pub")?)?;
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
          "private": "secrets.yaml"
        },
        {
          "step": "yaml",
          "direction": "import",
          "name": "secrets.yaml",
          "value": template
        },
        { "step": "key", "name": "key" },
        { "step": "yaml", "name": "secrets.yaml", "value": template },
        {
          "step": "sops",
          "direction": "export",
          "keys": ["age.pub"],
          "public": "secrets.enc.yaml",
          "private": "secrets.yaml"
        }
      ]
    })
    .to_string(),
  )?;
  let encrypted = second.read("secrets.enc.yaml")?;
  second.run(&spec).assert().success();

  assert_eq!(second.read("key")?, first.read("key")?);
  let state: toml::Table = second.read("state.toml")?.parse()?;
  assert!(state["files"]["secrets.yaml"].is_table());
  assert!(state["files"]["key"].is_table());
  assert_eq!(second.read("state.toml")?, first.read("state.toml")?);
  assert_eq!(second.read("secrets.enc.yaml")?, encrypted);
  Ok(())
}

/// The file is encrypted again for the keys of the step when they change, and
/// is left alone when they do not, which a run that kept it shows by the same
/// bytes
#[test]
fn test_sops_is_encrypted_again_when_the_keys_change() -> anyhow::Result<()> {
  let workspace = Workspace::new()?;
  let run = |name: &str, keys: &[&str]| -> anyhow::Result<String> {
    let spec = workspace.spec_text(
      name,
      &json!({
        "state": "state.toml",
        "steps": [
          { "step": "age-key", "public": "a.pub", "private": "a" },
          { "step": "age-key", "public": "b.pub", "private": "b" },
          { "step": "text", "name": "secret", "text": "kept safe" },
          plain_file("secret"),
          {
            "step": "sops",
            "direction": "export",
            "keys": keys,
            "public": "secrets.enc.yaml",
            "private": "secrets.yaml"
          }
        ]
      })
      .to_string(),
    )?;
    workspace.run(&spec).assert().success();
    workspace.read("secrets.enc.yaml")
  };
  let recipient = |key: &str| -> anyhow::Result<String> {
    Ok(workspace.read(key)?.trim().to_string())
  };

  let only_a = run("first.json", &["a.pub"])?;
  let (a, b) = (recipient("a.pub")?, recipient("b.pub")?);
  assert!(only_a.contains(&a) && !only_a.contains(&b));

  let kept = run("second.json", &["a.pub"])?;
  assert_eq!(kept, only_a);

  let both = run("third.json", &["a.pub", "b.pub"])?;
  assert!(both.contains(&a) && both.contains(&b));

  let kept = run("fourth.json", &["a.pub", "b.pub"])?;
  assert_eq!(kept, both);

  let only_b = run("fifth.json", &["b.pub"])?;
  assert!(only_b.contains(&b) && !only_b.contains(&a));
  Ok(())
}

/// `cryl step sops` takes the direction, the two files, and the keys as an
/// option
#[test]
fn test_sops_step_command() -> anyhow::Result<()> {
  let workspace = Workspace::new()?;
  let mut steps = round_trip();
  steps.truncate(4);
  let spec = workspace.spec(json!(steps))?;
  workspace.run(&spec).assert().success();

  workspace
    .cryl()
    .args([
      "step",
      "sops",
      "import",
      "secrets.enc.yaml",
      "from-command.yaml",
    ])
    .args(["--keys", "age"])
    .assert()
    .success();

  assert!(workspace.read("from-command.yaml")?.contains("kept safe"));
  Ok(())
}
