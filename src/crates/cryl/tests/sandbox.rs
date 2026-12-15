//! End-to-end tests of runs in the bubblewrap sandbox. The sandbox works in
//! a directory of its own, so these tests send what they check out through
//! bind mounts.

mod common;

use common::{Workspace, sha512};
use predicates::str::contains;
use serde_json::{Value, json};

/// Export everything of the sandbox working directory to `/out`
fn export_all() -> Value {
  json!({
    "step": "copy",
    "direction": "export",
    "path": "/out",
    "listing": { "type": "deep" }
  })
}

/// `--binds` for `/out`, bound to `outbox` next to the working directory
fn bind_out(workspace: &Workspace) -> anyhow::Result<String> {
  let outbox = workspace.outside("outbox");
  std::fs::create_dir_all(&outbox)?;
  Ok(format!("{}:/out", outbox.display()))
}

/// Steps run in the sandbox, not in the working directory, and send their
/// results out through a bind mount
#[test]
fn test_sandbox_runs_steps() -> anyhow::Result<()> {
  let workspace = Workspace::new()?;
  let spec = workspace.spec(json!([
    { "step": "text", "name": "hello.txt", "text": "Hello from the sandbox!" },
    { "step": "id", "name": "sub/my-id" },
    export_all()
  ]))?;

  workspace
    .run_sandboxed(&spec)
    .arg("--binds")
    .arg(bind_out(&workspace)?)
    .assert()
    .success();

  assert!(!workspace.work("hello.txt").exists());
  let outbox = |name| std::fs::read_to_string(workspace.outside(name));
  assert_eq!(outbox("outbox/hello.txt")?, "Hello from the sandbox!");
  assert_eq!(outbox("outbox/sub/my-id")?.len(), 16);
  Ok(())
}

/// `--ro-binds` mounts directories to import from, at their own path or at
/// another one
#[test]
fn test_sandbox_ro_binds() -> anyhow::Result<()> {
  let workspace = Workspace::new()?;
  let same = workspace.outside("same");
  let other = workspace.outside("other");
  common::write(&same.join("file"), "same path")?;
  common::write(&other.join("file"), "other path")?;
  let import = |path: Value, name: &str| {
    json!({
      "step": "copy",
      "direction": "import",
      "path": path,
      "listing": { "type": "map", "value": { name: "file" } }
    })
  };
  let spec = workspace.spec(json!([
    import(json!(same), "from-same"),
    import(json!("/other"), "from-other"),
    export_all()
  ]))?;

  workspace
    .run_sandboxed(&spec)
    .arg("--ro-binds")
    .arg(format!("{},{}:/other", same.display(), other.display()))
    .arg("--binds")
    .arg(bind_out(&workspace)?)
    .assert()
    .success();

  let outbox = |name| std::fs::read_to_string(workspace.outside(name));
  assert_eq!(outbox("outbox/from-same")?, "same path");
  assert_eq!(outbox("outbox/from-other")?, "other path");
  Ok(())
}

/// A dry run in the sandbox skips the exports too
#[test]
fn test_sandbox_dry_run() -> anyhow::Result<()> {
  let workspace = Workspace::new()?;
  let spec = workspace.spec(json!([
    { "step": "text", "name": "hello.txt", "text": "Hello!" },
    export_all()
  ]))?;

  workspace
    .run_sandboxed(&spec)
    .arg("--dry-run")
    .arg("--binds")
    .arg(bind_out(&workspace)?)
    .assert()
    .success();

  assert!(!workspace.outside("outbox/hello.txt").exists());
  Ok(())
}

/// The run arguments reach the run inside the sandbox
#[test]
fn test_sandbox_passes_arguments() -> anyhow::Result<()> {
  let workspace = Workspace::new()?;
  let script = workspace.spec(json!([
    {
      "step": "script",
      "name": "script.nu",
      "text": "\"ran\" | save --force /out/output.txt"
    }
  ]))?;

  workspace
    .run_sandboxed(&script)
    .arg("--binds")
    .arg(bind_out(&workspace)?)
    .assert()
    .failure()
    .stderr(contains("--allow-script"));
  workspace
    .run_sandboxed(&script)
    .arg("--allow-script")
    .arg("--binds")
    .arg(bind_out(&workspace)?)
    .assert()
    .success();
  assert_eq!(
    std::fs::read_to_string(workspace.outside("outbox/output.txt"))?,
    "ran"
  );

  workspace
    .run_sandboxed(&script)
    .args(["--allow-script", "--max-steps=0"])
    .assert()
    .failure()
    .stderr(contains("exceeds maximum allowed"));
  Ok(())
}

/// Settings from the environment are resolved outside the sandbox and reach
/// the run inside it, where the environment is empty
#[test]
fn test_sandbox_settings_from_the_environment() -> anyhow::Result<()> {
  let workspace = Workspace::new()?;
  let script = workspace.spec(json!([
    {
      "step": "script",
      "name": "script.nu",
      "text": "\"ran\" | save --force /out/output.txt"
    }
  ]))?;

  workspace
    .run_sandboxed(&script)
    .env("CRYL__ALLOW_SCRIPT", "true")
    .env("CRYL__BINDS", bind_out(&workspace)?)
    .assert()
    .success();
  assert_eq!(
    std::fs::read_to_string(workspace.outside("outbox/output.txt"))?,
    "ran"
  );
  Ok(())
}

/// The manifest in the sandbox describes how cryl was started outside it
#[test]
fn test_sandbox_manifest() -> anyhow::Result<()> {
  let workspace = Workspace::new()?;
  let spec = workspace.spec(json!([
    { "step": "manifest", "path": "manifest.json" },
    export_all()
  ]))?;

  workspace
    .run_sandboxed(&spec)
    .arg("--binds")
    .arg(bind_out(&workspace)?)
    .env("CRYL_TEST_VARIABLE", "value")
    .assert()
    .success();

  let written: Value = serde_json::from_str(&std::fs::read_to_string(
    workspace.outside("outbox/manifest.json"),
  )?)?;
  let working_directory = workspace.work(".").canonicalize()?;
  assert_eq!(
    written["working_directory_hash"],
    sha512(working_directory.to_string_lossy().as_bytes())
  );
  assert_eq!(
    written["environment_hashes"]["CRYL_TEST_VARIABLE"],
    sha512(b"value")
  );
  Ok(())
}

/// What the sandbox writes outside of what is bound from the host is in
/// memory and gone after the run, and the host is left with nothing, not even
/// the specification
#[test]
fn test_sandbox_leaves_nothing_behind() -> anyhow::Result<()> {
  let workspace = Workspace::new()?;
  let spec = workspace.spec(json!([
    { "step": "working-directory", "path": "/stray" },
    { "step": "text", "name": "secret.txt", "text": "secret" }
  ]))?;

  workspace.run_sandboxed(&spec).assert().success();

  assert!(!workspace.work("secret.txt").exists());
  assert_eq!(std::fs::read_dir(workspace.tmp())?.count(), 0);
  Ok(())
}

/// A run that fails inside the sandbox leaves nothing behind either
#[test]
fn test_sandbox_leaves_nothing_behind_after_a_failure() -> anyhow::Result<()> {
  let workspace = Workspace::new()?;
  let spec = workspace.spec(json!([
    { "step": "text", "name": "secret.txt", "text": "secret" },
    {
      "step": "copy",
      "direction": "import",
      "path": "/missing",
      "listing": { "type": "flat" }
    }
  ]))?;

  workspace.run_sandboxed(&spec).assert().failure();

  assert_eq!(std::fs::read_dir(workspace.tmp())?.count(), 0);
  Ok(())
}

/// The root of the sandbox is a `ramfs`, which is in memory and never swapped
#[test]
fn test_sandbox_root_is_a_ramfs() -> anyhow::Result<()> {
  let workspace = Workspace::new()?;
  let spec = workspace.spec(json!([
    {
      "step": "copy",
      "direction": "import",
      "path": "/proc/self",
      "listing": { "type": "map", "value": { "mounts": "mountinfo" } }
    },
    export_all()
  ]))?;

  workspace
    .run_sandboxed(&spec)
    .arg("--binds")
    .arg(bind_out(&workspace)?)
    .assert()
    .success();

  let mounts = std::fs::read_to_string(workspace.outside("outbox/mounts"))?;
  let root = mounts
    .lines()
    .find(|line| line.split(' ').nth(4) == Some("/"))
    .unwrap_or_default();
  assert!(root.contains(" - ramfs "), "the root is: {root}");
  Ok(())
}

/// The sandbox says so when it cannot start
#[test]
fn test_sandbox_without_unshare_fails_clearly() -> anyhow::Result<()> {
  let workspace = Workspace::new()?;
  let spec = workspace.spec(json!([
    { "step": "text", "name": "a.txt", "text": "a" }
  ]))?;

  workspace
    .run_sandboxed(&spec)
    .env("PATH", "")
    .assert()
    .failure()
    .stderr(contains("Failed to start the sandbox with unshare"));
  Ok(())
}

/// An invalid specification fails in the sandbox too
#[test]
fn test_sandbox_invalid_specification() -> anyhow::Result<()> {
  let workspace = Workspace::new()?;
  let spec = workspace.spec(json!([{ "step": "nebula" }]))?;

  workspace.run_sandboxed(&spec).assert().failure();
  Ok(())
}
