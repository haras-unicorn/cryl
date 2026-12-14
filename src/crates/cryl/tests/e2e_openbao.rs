//! OpenBao E2E tests for cryl
//!
//! These tests run the cryl binary with the openbao step
//! using testcontainers to spin up a real OpenBao instance.

mod common;

use common::Workspace;
use serde_json::json;
use serial_test::serial;
use std::process::Command as StdCommand;
use std::time::{Duration, Instant};
use testcontainers::{
  ContainerAsync, GenericImage, ImageExt, core::IntoContainerPort,
  runners::AsyncRunner,
};
use tokio::net::TcpStream;

/// Helper to read what a container printed, for failure messages
async fn container_logs(container: &ContainerAsync<GenericImage>) -> String {
  let stdout = container.stdout_to_vec().await.unwrap_or_default();
  let stderr = container.stderr_to_vec().await.unwrap_or_default();
  format!(
    "container stdout:\n{}\ncontainer stderr:\n{}",
    String::from_utf8_lossy(&stdout),
    String::from_utf8_lossy(&stderr)
  )
}

/// Helper to start an OpenBao container for testing
async fn openbao_container(
  root_token: &str,
) -> anyhow::Result<ContainerAsync<GenericImage>> {
  let container = GenericImage::new("openbao/openbao", "2.7.2")
    .with_exposed_port(8200.tcp())
    .with_env_var("BAO_DEV_ROOT_TOKEN_ID", root_token)
    .start()
    .await?;

  let host_port = container.get_host_port_ipv4(8200.tcp()).await?;
  let addr = format!("127.0.0.1:{}", host_port);

  let start = Instant::now();
  let timeout = Duration::from_secs(30);

  loop {
    match TcpStream::connect(&addr).await {
      Ok(_) => break,
      Err(_) if start.elapsed() < timeout => {
        tokio::time::sleep(Duration::from_millis(100)).await;
        continue;
      }
      Err(e) => {
        return Err(anyhow::anyhow!(
          "OpenBao port never became reachable: {}\n{}",
          e,
          container_logs(&container).await
        ));
      }
    }
  }

  let address = format!("http://{}", addr);
  let client = reqwest::Client::new();
  let health_timeout = Duration::from_secs(10);

  loop {
    match client
      .get(format!("{}/v1/sys/health", address))
      .timeout(health_timeout)
      .send()
      .await
    {
      Ok(resp) if resp.status().is_success() => break,
      _ if start.elapsed() < timeout => {
        tokio::time::sleep(Duration::from_millis(500)).await;
        continue;
      }
      _ => {
        return Err(anyhow::anyhow!(
          "OpenBao health check never passed\n{}",
          container_logs(&container).await
        ));
      }
    }
  }

  #[allow(unsafe_code, reason = "Tested in serial tests")]
  unsafe {
    std::env::set_var("VAULT_ADDR", &address);
    std::env::set_var("VAULT_TOKEN", root_token);
    std::env::set_var("VAULT_SKIP_VERIFY", "true");
  }

  StdCommand::new("bao")
    .args(["secrets", "enable", "-path=kv", "kv-v2"])
    .output()?;

  Ok(container)
}

fn openbao(
  direction: &str,
  path: &str,
  listing: serde_json::Value,
) -> serde_json::Value {
  json!({
    "step": "openbao",
    "direction": direction,
    "path": path,
    "listing": listing
  })
}

fn bao_get(path: &str) -> anyhow::Result<Option<serde_json::Value>> {
  let output = StdCommand::new("bao")
    .args(["kv", "get", "-format=json", path])
    .output()?;
  if !output.status.success() {
    return Ok(None);
  }
  let json: serde_json::Value = serde_json::from_slice(&output.stdout)?;
  Ok(Some(json["data"]["data"].clone()))
}

/// Export the files of the working directory to OpenBao
#[tokio::test]
#[serial]
async fn test_openbao_export() -> anyhow::Result<()> {
  let _container = openbao_container("cryl-openbao-export-e2e").await?;
  let workspace = Workspace::new()?;
  let spec = workspace.spec(json!([
    { "step": "text", "name": "config.json", "text": "{\"port\": 8080}" },
    { "step": "text", "name": "secret.key", "text": "my-secret-key-123" },
    openbao("export", "kv/exported-app", json!({ "type": "flat" }))
  ]))?;

  workspace.run(&spec).assert().success();

  assert_eq!(
    bao_get("kv/exported-app")?,
    Some(json!({
      "config.json": "{\"port\": 8080}",
      "secret.key": "my-secret-key-123"
    }))
  );
  Ok(())
}

/// What one run exports, another run imports, nested files included
#[tokio::test]
#[serial]
async fn test_openbao_round_trip() -> anyhow::Result<()> {
  let _container = openbao_container("cryl-openbao-round-trip-e2e").await?;
  let exporting = Workspace::new()?;
  let export = exporting.spec(json!([
    { "step": "text", "name": "top.txt", "text": "top" },
    { "step": "text", "name": "nested/deep/file.txt", "text": "deep" },
    openbao("export", "kv/round-trip", json!({ "type": "deep" }))
  ]))?;
  exporting.run(&export).assert().success();

  let importing = Workspace::new()?;
  let import = importing.spec(json!([openbao(
    "import",
    "kv/round-trip",
    json!({ "type": "list", "value": ["top.txt", "nested/deep/file.txt"] })
  )]))?;
  importing.run(&import).assert().success();

  assert_eq!(importing.read("top.txt")?, "top");
  assert_eq!(importing.read("nested/deep/file.txt")?, "deep");
  Ok(())
}

/// A dry run does not export to OpenBao
#[tokio::test]
#[serial]
async fn test_openbao_dry_run() -> anyhow::Result<()> {
  let _container = openbao_container("cryl-openbao-dry-run-e2e").await?;
  let workspace = Workspace::new()?;
  let spec = workspace.spec(json!([
    { "step": "text", "name": "secret.txt", "text": "not exported" },
    openbao("export", "kv/dry-run-app", json!({ "type": "flat" }))
  ]))?;

  workspace.run(&spec).arg("--dry-run").assert().success();

  assert_eq!(workspace.read("secret.txt")?, "not exported");
  assert_eq!(bao_get("kv/dry-run-app")?, None);
  Ok(())
}

/// Importing a path that does not exist fails, unless failing is allowed
#[tokio::test]
#[serial]
async fn test_openbao_import_missing() -> anyhow::Result<()> {
  let _container = openbao_container("cryl-openbao-missing-e2e").await?;
  let workspace = Workspace::new()?;
  let listing = json!({ "type": "map", "value": {} });
  let mut step = openbao("import", "kv/missing", listing);

  let failing = workspace.spec(json!([step.clone()]))?;
  workspace.run(&failing).assert().failure();

  step["allow_fail"] = json!(true);
  let allowed = workspace.spec(json!([step]))?;
  workspace.run(&allowed).assert().success();
  Ok(())
}
