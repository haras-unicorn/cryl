//! End-to-end tests of the settings every run takes: `--dry-run`,
//! `--allow-script` and the limits, from the command line and the environment

mod common;

use common::Workspace;
use predicates::str::contains;
use serde_json::json;

fn texts(count: usize) -> serde_json::Value {
  (0..count)
    .map(|index| {
      json!({ "step": "text", "name": format!("{index}.txt"), "text": "x" })
    })
    .collect()
}

/// A dry run skips the steps that export and runs the rest
#[test]
fn test_dry_run_skips_exports() -> anyhow::Result<()> {
  let workspace = Workspace::new()?;
  common::write(&workspace.outside("inbox/imported.txt"), "imported")?;
  let spec = workspace.spec(json!([
    {
      "step": "copy",
      "direction": "import",
      "path": workspace.outside("inbox"),
      "listing": { "type": "flat" }
    },
    { "step": "text", "name": "generated.txt", "text": "generated" },
    {
      "step": "copy",
      "direction": "export",
      "path": workspace.outside("outbox"),
      "listing": { "type": "flat" }
    }
  ]))?;

  workspace.run(&spec).arg("--dry-run").assert().success();

  assert_eq!(workspace.read("imported.txt")?, "imported");
  assert_eq!(workspace.read("generated.txt")?, "generated");
  assert!(!workspace.outside("outbox").exists());
  Ok(())
}

/// `--max-steps` refuses longer specifications before any step runs
#[test]
fn test_max_steps() -> anyhow::Result<()> {
  let workspace = Workspace::new()?;
  let spec = workspace.spec(texts(3))?;

  workspace
    .run(&spec)
    .arg("--max-steps=2")
    .assert()
    .failure()
    .stderr(contains("exceeds maximum allowed"));
  assert!(!workspace.work("0.txt").exists());

  workspace.run(&spec).arg("--max-steps=3").assert().success();
  assert!(workspace.work("2.txt").exists());
  Ok(())
}

/// Settings can come from `CRYL__` environment variables, and flags win
#[test]
fn test_settings_from_the_environment() -> anyhow::Result<()> {
  let workspace = Workspace::new()?;
  let spec = workspace.spec(texts(3))?;

  workspace
    .run(&spec)
    .env("CRYL__MAX_STEPS", "2")
    .assert()
    .failure()
    .stderr(contains("exceeds maximum allowed"));

  workspace
    .run(&spec)
    .env("CRYL__MAX_STEPS", "2")
    .arg("--max-steps=3")
    .assert()
    .success();
  assert!(workspace.work("2.txt").exists());
  Ok(())
}

/// A boolean setting in the environment turns the setting on
#[test]
fn test_dry_run_from_the_environment() -> anyhow::Result<()> {
  let workspace = Workspace::new()?;
  let spec = workspace.spec(json!([
    { "step": "text", "name": "generated.txt", "text": "generated" },
    {
      "step": "copy",
      "direction": "export",
      "path": workspace.outside("outbox"),
      "listing": { "type": "flat" }
    }
  ]))?;

  workspace
    .run(&spec)
    .env("CRYL__DRY_RUN", "true")
    .assert()
    .success();

  assert_eq!(workspace.read("generated.txt")?, "generated");
  assert!(!workspace.outside("outbox").exists());
  Ok(())
}

/// The command line wins over the environment in both directions: `--name`
/// turns an on/off setting on and `--name=false` turns it off
#[test]
fn test_command_line_turns_settings_off() -> anyhow::Result<()> {
  let workspace = Workspace::new()?;
  let spec = workspace.spec(json!([
    { "step": "text", "name": "generated.txt", "text": "generated" },
    {
      "step": "copy",
      "direction": "export",
      "path": workspace.outside("outbox"),
      "listing": { "type": "flat" }
    }
  ]))?;

  workspace
    .run(&spec)
    .env("CRYL__DRY_RUN", "true")
    .arg("--dry-run=false")
    .assert()
    .success();
  assert!(workspace.outside("outbox/generated.txt").exists());
  Ok(())
}

/// A flag without a value does not take the specification path as its value,
/// wherever it is
#[test]
fn test_flag_before_the_specification_path() -> anyhow::Result<()> {
  let workspace = Workspace::new()?;
  let spec = workspace.spec(texts(1))?;

  workspace
    .cryl()
    .args(["path", "--dry-run", "--nosandbox"])
    .arg(&spec)
    .assert()
    .success();
  assert!(workspace.work("0.txt").exists());
  Ok(())
}

/// A value that is not valid for its setting is refused
#[test]
fn test_invalid_setting_is_refused() -> anyhow::Result<()> {
  let workspace = Workspace::new()?;
  let spec = workspace.spec(texts(1))?;

  workspace
    .run(&spec)
    .env("CRYL__MAX_STEPS", "many")
    .assert()
    .failure()
    .stderr(contains("Invalid settings"));
  assert!(!workspace.work("0.txt").exists());
  Ok(())
}

/// By default 1024 steps are allowed and 1025 are not
#[test]
fn test_default_max_steps() -> anyhow::Result<()> {
  let workspace = Workspace::new()?;

  let allowed = workspace.spec(texts(1024))?;
  workspace.run(&allowed).assert().success();

  let refused = workspace.spec(texts(1025))?;
  workspace
    .run(&refused)
    .assert()
    .failure()
    .stderr(contains("exceeds maximum allowed"));
  Ok(())
}

/// `--max-specification-size` refuses larger specifications
#[test]
fn test_max_specification_size() -> anyhow::Result<()> {
  let workspace = Workspace::new()?;
  let spec = workspace.spec(texts(1))?;

  workspace
    .run(&spec)
    .arg("--max-specification-size=20")
    .assert()
    .failure()
    .stderr(contains("exceeds maximum allowed"));

  workspace
    .run(&spec)
    .arg("--max-specification-size=500")
    .assert()
    .success();
  Ok(())
}

/// The script step only runs with `--allow-script`, also in a dry run
#[test]
fn test_allow_script() -> anyhow::Result<()> {
  let workspace = Workspace::new()?;
  let spec = workspace.spec(json!([
    {
      "step": "script",
      "name": "script.nu",
      "text": "\"ran\" | save --force output.txt"
    }
  ]))?;

  workspace
    .run(&spec)
    .assert()
    .failure()
    .stderr(contains("--allow-script"));
  assert!(!workspace.work("output.txt").exists());

  workspace
    .run(&spec)
    .args(["--allow-script", "--dry-run"])
    .assert()
    .success();
  assert_eq!(workspace.read("output.txt")?, "ran");
  Ok(())
}
