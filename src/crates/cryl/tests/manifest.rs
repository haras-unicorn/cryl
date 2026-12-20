//! End-to-end tests of the manifest step

mod common;

use common::{Workspace, sha512};
use serde_json::{Value, json};

fn manifest(path: &str) -> Value {
  json!({ "step": "manifest", "path": path })
}

fn read_manifest(workspace: &Workspace, name: &str) -> anyhow::Result<Value> {
  Ok(serde_json::from_str(&workspace.read(name)?)?)
}

/// No manifest is written unless a step asks for one
#[test]
fn test_no_manifest_without_the_step() -> anyhow::Result<()> {
  let workspace = Workspace::new()?;
  let spec = workspace.spec(json!([
    { "step": "text", "name": "file.txt", "text": "content" }
  ]))?;

  workspace.run(&spec).assert().success();

  let names = std::fs::read_dir(workspace.work("."))?
    .map(|entry| Ok(entry?.file_name()))
    .collect::<anyhow::Result<Vec<_>>>()?;
  assert_eq!(names, ["file.txt"]);
  Ok(())
}

/// The manifest hashes every file of the working directory but itself, and
/// how cryl was started
#[test]
fn test_manifest_hashes() -> anyhow::Result<()> {
  let workspace = Workspace::new()?;
  let steps = json!([
    { "step": "text", "name": "file.txt", "text": "content" },
    { "step": "text", "name": "sub/nested.txt", "text": "nested" },
    manifest("cryl-manifest.json")
  ]);
  let spec = workspace.spec(steps.clone())?;

  workspace
    .run(&spec)
    .env("CRYL_TEST_VARIABLE", "value")
    .assert()
    .success();

  let written = read_manifest(&workspace, "cryl-manifest.json")?;
  assert_eq!(
    written["output_hashes"],
    json!({
      "file.txt": sha512(b"content"),
      "sub/nested.txt": sha512(b"nested")
    })
  );
  let spec_content = std::fs::read(&spec)?;
  assert_eq!(written["spec_hash"], sha512(&spec_content));
  assert_eq!(written["spec_format"], "json");
  let command_line = format!(
    "{} path {} --nosandbox",
    common::cryl_path().display(),
    spec.display()
  );
  assert_eq!(written["cli_hash"], sha512(command_line.as_bytes()));
  let working_directory = workspace.work(".").canonicalize()?;
  assert_eq!(
    written["working_directory_hash"],
    sha512(working_directory.to_string_lossy().as_bytes())
  );
  assert_eq!(
    written["environment_hashes"]["CRYL_TEST_VARIABLE"],
    sha512(b"value")
  );
  assert_eq!(written["cryl_version"], env!("CARGO_PKG_VERSION"));
  assert!(written.get("timestamp").is_none());
  assert!(written["tools"]["openssl"]["path"].is_string());
  Ok(())
}

/// A manifest after `working-directory` covers only that directory, and a
/// manifest of the directory above covers the one below, manifest included
#[test]
fn test_manifest_composes_for_subdirectories() -> anyhow::Result<()> {
  let workspace = Workspace::new()?;
  let spec = workspace.spec(json!([
    { "step": "text", "name": "top.txt", "text": "top" },
    { "step": "working-directory", "path": "sub" },
    { "step": "text", "name": "nested.txt", "text": "nested" },
    manifest("manifest.json"),
    { "step": "working-directory", "path": ".." },
    manifest("manifest.json")
  ]))?;

  workspace.run(&spec).assert().success();

  let below = read_manifest(&workspace, "sub/manifest.json")?;
  assert_eq!(
    below["output_hashes"],
    json!({ "nested.txt": sha512(b"nested") })
  );
  let above = read_manifest(&workspace, "manifest.json")?;
  let hashes = above["output_hashes"]
    .as_object()
    .cloned()
    .unwrap_or_default();
  let mut keys = hashes.keys().collect::<Vec<_>>();
  keys.sort();
  assert_eq!(keys, ["sub/manifest.json", "sub/nested.txt", "top.txt"]);
  Ok(())
}

/// The manifest is written in the format of its extension, or the one given
#[test]
fn test_manifest_formats() -> anyhow::Result<()> {
  let workspace = Workspace::new()?;
  let spec = workspace.spec(json!([
    manifest("manifest.yaml"),
    { "step": "manifest", "path": "manifest.txt", "format": "toml" }
  ]))?;

  workspace.run(&spec).assert().success();

  let yaml: Value = serde_yaml::from_str(&workspace.read("manifest.yaml")?)?;
  assert_eq!(yaml["spec_format"], "json");
  let toml: Value = toml::from_str(&workspace.read("manifest.txt")?)?;
  assert!(toml["output_hashes"]["manifest.yaml"].is_string());
  Ok(())
}

/// The manifest hashes the files as they end, also the ones a step after it
/// writes, and it does not change when nothing else does
#[test]
fn test_manifest_is_made_again_at_the_end_and_then_stays() -> anyhow::Result<()>
{
  let workspace = Workspace::new()?;
  let spec = workspace.spec(json!([
    { "step": "text", "name": "first", "text": "first" },
    manifest("manifest.json"),
    { "step": "text", "name": "last", "text": "last" }
  ]))?;

  workspace.run(&spec).assert().success();
  let written = read_manifest(&workspace, "manifest.json")?;
  assert_eq!(
    written["output_hashes"],
    json!({ "first": sha512(b"first"), "last": sha512(b"last") })
  );

  workspace.run(&spec).assert().success();
  assert_eq!(read_manifest(&workspace, "manifest.json")?, written);
  Ok(())
}

/// A manifest is not written when a step before it fails
#[test]
fn test_manifest_not_written_after_failure() -> anyhow::Result<()> {
  let workspace = Workspace::new()?;
  let spec = workspace.spec(json!([
    {
      "step": "copy",
      "direction": "import",
      "path": workspace.outside("missing"),
      "listing": { "type": "flat" }
    },
    manifest("cryl-manifest.json")
  ]))?;

  workspace.run(&spec).assert().failure();

  assert!(!workspace.work("cryl-manifest.json").exists());
  Ok(())
}

/// `cryl step manifest` works without a specification
#[test]
fn test_manifest_step_command() -> anyhow::Result<()> {
  let workspace = Workspace::new()?;
  workspace.write("file.txt", "content")?;

  workspace
    .cryl()
    .args(["step", "manifest", "manifest.json"])
    .args(["--state", "../state.toml"])
    .assert()
    .success();

  let written = read_manifest(&workspace, "manifest.json")?;
  assert_eq!(written["spec_hash"], Value::Null);
  assert_eq!(
    written["output_hashes"],
    json!({ "file.txt": sha512(b"content") })
  );
  Ok(())
}
