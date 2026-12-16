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
    .args(["step", "text", "b.txt", "b", "--state", "state.toml"])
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

fn is_unapproved_warning(event: &Value, step: &str, algorithm: &str) -> bool {
  event["level"] == "WARN"
    && event["step"] == step
    && event["algorithm"] == algorithm
}

/// An algorithm the NSA does not approve still works, and warns at the
/// default log level. The default algorithm does not warn.
#[test]
fn test_unapproved_algorithms_warn() -> anyhow::Result<()> {
  let workspace = Workspace::new()?;
  let root = |algorithm: Option<&str>| {
    let mut step = json!({
      "step": "tls-root",
      "common_name": "Root",
      "organization": "Org",
      "config": "ca.conf",
      "private": "ca.key",
      "public": "ca.crt"
    });
    if let Some(algorithm) = algorithm {
      step["algorithm"] = json!(algorithm);
    }
    json!([step])
  };

  let spec = workspace.spec(root(Some("ec")))?;
  let output = workspace.run(&spec).output()?;
  assert!(output.status.success());
  assert!(
    events(&output.stderr)
      .iter()
      .any(|event| is_unapproved_warning(event, "tls-root", "ec"))
  );

  for approved in [None, Some("ml-dsa-87"), Some("ec-p384"), Some("rsa")] {
    let workspace = Workspace::new()?;
    let spec = workspace.spec(root(approved))?;
    let output = workspace.run(&spec).output()?;
    assert!(output.status.success());
    assert!(events(&output.stderr).is_empty());
  }
  Ok(())
}

/// WireGuard has no approved algorithm, so its step warns on every run, and
/// an SSH key warns only when it asks for ed25519
#[test]
fn test_wireguard_and_ed25519_warn() -> anyhow::Result<()> {
  let workspace = Workspace::new()?;
  let spec = workspace.spec(json!([
    { "step": "wireguard-key", "public": "wg.pub", "private": "wg.key" },
    { "step": "wireguard-key", "public": "wg.pub", "private": "wg.key" },
    {
      "step": "ssh-key",
      "comment": "old",
      "public": "old.pub",
      "private": "old",
      "algorithm": "ed25519"
    },
    {
      "step": "ssh-key",
      "comment": "new",
      "public": "new.pub",
      "private": "new"
    }
  ]))?;

  let output = workspace.run(&spec).output()?;

  assert!(output.status.success());
  let events = events(&output.stderr);
  let count = |step: &str, algorithm: &str| {
    events
      .iter()
      .filter(|event| is_unapproved_warning(event, step, algorithm))
      .count()
  };
  assert_eq!(count("wireguard-key", "curve25519"), 2);
  assert_eq!(count("ssh-key", "ed25519"), 1);
  assert_eq!(events.len(), 3);
  Ok(())
}
