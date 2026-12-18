//! End-to-end tests of the `share` step: what it splits, it combines

mod common;

use common::Workspace;
use serde_json::json;

fn split() -> serde_json::Value {
  json!({
    "step": "share",
    "direction": "export",
    "key": "key",
    "threshold": 2,
    "prefix": "shares/share",
    "count": 3
  })
}

fn combine(shares: &[&str]) -> serde_json::Value {
  json!({
    "step": "share",
    "direction": "import",
    "key": "rebuilt",
    "threshold": 2,
    "shares": shares
  })
}

/// Any two of three shares rebuild the key, and a run that goes on keeps
/// the shares and the key
#[test]
fn test_share_round_trip() -> anyhow::Result<()> {
  let workspace = Workspace::new()?;
  let spec = workspace.spec(json!([
    { "step": "key", "name": "key" },
    split(),
    combine(&["shares/share-0", "shares/share-2"])
  ]))?;

  workspace.run(&spec).assert().success();

  assert_eq!(
    workspace.read("rebuilt")?,
    format!("{}\n", workspace.read("key")?)
  );
  let share = workspace.read("shares/share-0")?;
  workspace.run(&spec).assert().success();
  assert_eq!(workspace.read("shares/share-0")?, share);
  Ok(())
}

/// The arguments of the other direction are an error
#[test]
fn test_share_refuses_arguments_of_the_other_direction() -> anyhow::Result<()> {
  let workspace = Workspace::new()?;
  let mut wrong = split();
  wrong["shares"] = json!(["a", "b"]);
  let spec =
    workspace.spec(json!([{ "step": "key", "name": "key" }, wrong]))?;

  workspace.run(&spec).assert().failure();

  assert!(!workspace.work("shares").exists());
  Ok(())
}

/// `cryl step share` takes the direction, and the shares as an option
#[test]
fn test_share_step_command() -> anyhow::Result<()> {
  let workspace = Workspace::new()?;
  workspace.write("key", "secret-key")?;
  let state = ["--state", "../state.toml"];

  workspace
    .cryl()
    .args(["step", "share", "export", "key", "--threshold", "2"])
    .args(["--prefix", "share", "--count", "3"])
    .args(state)
    .assert()
    .success();
  workspace
    .cryl()
    .args(["step", "share", "import", "rebuilt", "--threshold", "2"])
    .args(["--shares", "share-1,share-2"])
    .args(state)
    .assert()
    .success();

  assert_eq!(workspace.read("rebuilt")?, "secret-key\n");
  Ok(())
}
