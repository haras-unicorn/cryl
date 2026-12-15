//! End-to-end tests of what cryl logs: JSON lines on stderr, with the text of
//! the event in `message`

mod common;

use common::Workspace;
use predicates::str::contains;
use serde_json::{Value, json};

/// The lines of `stderr` that are JSON objects
fn events(stderr: &[u8]) -> Vec<Value> {
  String::from_utf8_lossy(stderr)
    .lines()
    .filter_map(|line| serde_json::from_str(line).ok())
    .collect()
}

fn has_step_event(events: &[Value], message: &str, step: &str) -> bool {
  events
    .iter()
    .any(|event| event["message"] == message && event["step"] == step)
}

/// By default nothing but warnings and errors is logged
#[test]
fn test_nothing_is_logged_by_default() -> anyhow::Result<()> {
  let workspace = Workspace::new()?;
  let spec = workspace.spec(json!([
    { "step": "text", "name": "a.txt", "text": "a" }
  ]))?;

  let output = workspace.run(&spec).output()?;

  assert!(output.status.success());
  assert!(events(&output.stderr).is_empty());
  Ok(())
}

/// With `--log=info` every step is logged as a JSON line, with its name
#[test]
fn test_steps_are_logged() -> anyhow::Result<()> {
  let workspace = Workspace::new()?;
  let spec = workspace.spec(json!([
    { "step": "text", "name": "a.txt", "text": "a" },
    { "step": "id", "name": "id" }
  ]))?;

  let output = workspace.run(&spec).arg("--log=info").output()?;

  assert!(output.status.success());
  let events = events(&output.stderr);
  assert!(has_step_event(&events, "Running the step", "text"));
  assert!(has_step_event(&events, "Running the step", "id"));
  assert!(events.iter().all(|event| event["timestamp"].is_string()));
  Ok(())
}

/// The environment sets the filter too, and a dry run says what it skipped
#[test]
fn test_log_from_the_environment() -> anyhow::Result<()> {
  let workspace = Workspace::new()?;
  let spec = workspace.spec(json!([
    {
      "step": "copy",
      "direction": "export",
      "path": workspace.outside("outbox"),
      "listing": { "type": "flat" }
    }
  ]))?;

  let output = workspace
    .run(&spec)
    .env("CRYL__LOG", "info")
    .arg("--dry-run")
    .output()?;

  assert!(output.status.success());
  assert!(has_step_event(
    &events(&output.stderr),
    "Skipping the step in a dry run",
    "copy"
  ));
  Ok(())
}

/// Tools are logged by name at `debug`, and neither their arguments nor their
/// output, because those can carry secrets
#[test]
fn test_tools_are_logged_without_secrets() -> anyhow::Result<()> {
  let workspace = Workspace::new()?;
  workspace.write("passphrase", "hunter2-hunter2")?;
  let spec = workspace.spec(json!([
    {
      "step": "ssh-key",
      "comment": "test",
      "public": "key.pub",
      "private": "key",
      "password": "passphrase"
    }
  ]))?;

  let output = workspace.run(&spec).arg("--log=debug").output()?;

  assert!(output.status.success());
  let stderr = String::from_utf8_lossy(&output.stderr);
  assert!(
    events(&output.stderr)
      .iter()
      .any(|event| event["message"] == "Running the tool"
        && event["tool"] == "ssh-keygen")
  );
  assert!(!stderr.contains("hunter2-hunter2"));
  Ok(())
}

/// Logging works inside the sandbox, and `cryl step` logs too
#[test]
fn test_logging_in_the_sandbox_and_in_steps() -> anyhow::Result<()> {
  let workspace = Workspace::new()?;
  let spec = workspace.spec(json!([
    { "step": "text", "name": "a.txt", "text": "a" }
  ]))?;

  let output = workspace.run_sandboxed(&spec).arg("--log=info").output()?;
  assert!(output.status.success());
  assert!(has_step_event(
    &events(&output.stderr),
    "Running the step",
    "text"
  ));

  let output = workspace
    .cryl()
    .env("CRYL__LOG", "info")
    .args(["step", "text", "b.txt", "b"])
    .output()?;
  assert!(output.status.success());
  assert!(has_step_event(
    &events(&output.stderr),
    "Running the step",
    "text"
  ));
  Ok(())
}

/// A filter that is not valid is refused
#[test]
fn test_invalid_log_filter_is_refused() -> anyhow::Result<()> {
  let workspace = Workspace::new()?;
  let spec = workspace.spec(json!([
    { "step": "text", "name": "a.txt", "text": "a" }
  ]))?;

  workspace
    .run(&spec)
    .arg("--log=cryl=loud")
    .assert()
    .failure()
    .stderr(contains("Invalid log filter"));
  assert!(!workspace.work("a.txt").exists());
  Ok(())
}
