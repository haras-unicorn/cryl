//! Running a specification again inside the bubblewrap sandbox, and what the
//! process outside hands over to the one inside

use std::collections::HashMap;
use std::ffi::OsString;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};

use cryl::prelude::*;
use cryl::tools;
use itertools::Itertools;

use crate::cli::{CommonArgs, SandboxArgs};

/// Set inside the sandbox, so the process there runs the steps itself
const SANDBOX: &str = "CRYL_SANDBOX";
/// The command line cryl was started with outside the sandbox
const COMMAND_LINE: &str = "CRYL_CLI_INVOCATION";
/// The canonical working directory outside the sandbox
const WORKING_DIRECTORY: &str = "CRYL_WORKING_DIRECTORY";
/// The environment outside the sandbox, as a JSON object
const ENVIRONMENT: &str = "CRYL_ENVIRONMENT";

/// Where the sandbox has its tools, its only `PATH`
const TOOLS: &str = "/tools";
/// Where the sandbox has the specification
const SPECIFICATION: &str = "/spec";
/// Where the sandbox has cryl when it is not in the Nix store
const CRYL: &str = "/bin/cryl";
/// The Nix store, mounted read only when there is one
const NIX_STORE: &str = "/nix/store";

/// The bwrap arguments every sandbox starts with: new namespaces, root in its
/// own user namespace, an empty environment, and empty working, temporary and
/// home directories
const STATIC_ARGS: &[&str] = &[
  "--unshare-all",
  "--unshare-user",
  "--uid",
  "0",
  "--gid",
  "0",
  "--clearenv",
  "--setenv",
  SANDBOX,
  "1",
  "--setenv",
  "LC_ALL",
  "C.UTF-8",
  "--setenv",
  "LANG",
  "C.UTF-8",
  "--setenv",
  "PATH",
  TOOLS,
  "--setenv",
  "TMPDIR",
  "/tmp",
  "--setenv",
  "HOME",
  "/home",
  "--proc",
  "/proc",
  "--dev",
  "/dev",
  "--tmpfs",
  "/tmp",
  "--dir",
  "/home",
  "--dir",
  "/bin",
  "--tmpfs",
  "/work",
  "--chdir",
  "/work",
];

/// Whether this process runs inside the sandbox
pub fn inside() -> bool {
  std::env::var_os(SANDBOX).is_some()
}

/// How the user started cryl. Inside the sandbox that is what the process
/// outside handed over, because the sandbox has its own working directory
/// and environment.
pub fn invocation(
  specification: Option<SpecificationSource>,
) -> CrylResult<Invocation> {
  let command_line =
    std::env::var(COMMAND_LINE).unwrap_or_else(|_| std::env::args().join(" "));
  let environment = std::env::var(ENVIRONMENT)
    .ok()
    .and_then(|environment| serde_json::from_str(&environment).ok())
    .unwrap_or_else(|| std::env::vars().collect());
  let working_directory = match std::env::var(WORKING_DIRECTORY) {
    Ok(working_directory) => working_directory,
    Err(_) => canonical_working_directory()?,
  };
  Ok(Invocation {
    command_line,
    working_directory,
    environment,
    specification,
  })
}

/// Run the specification `content` again inside the sandbox. What the
/// process inside prints goes straight to this process' output.
pub fn run(
  common: &CommonArgs,
  sandbox: &SandboxArgs,
  path: Option<&Path>,
  content: &str,
) -> CrylResult<()> {
  let scratch = tempfile::tempdir()?;
  let mut arguments = Arguments::default();
  arguments.extend(STATIC_ARGS);
  if sandbox.allow_net {
    arguments.push("--share-net");
  }
  arguments.setenv(COMMAND_LINE, std::env::args().join(" "));
  arguments.setenv(WORKING_DIRECTORY, canonical_working_directory()?);
  let environment = std::env::vars().collect::<HashMap<_, _>>();
  arguments.setenv(ENVIRONMENT, serde_json::to_string(&environment)?);
  for name in &sandbox.env {
    arguments.setenv(name, std::env::var(name)?);
  }

  if Path::new(NIX_STORE).exists() {
    arguments.bind("--ro-bind", NIX_STORE, NIX_STORE);
  }
  let cryl = cryl_inside(&mut arguments)?;

  let name = path
    .and_then(Path::file_name)
    .map(PathBuf::from)
    .unwrap_or_else(|| PathBuf::from("spec"));
  let specification = scratch.path().join(&name);
  std::fs::write(&specification, content)?;
  let specification_inside = Path::new(SPECIFICATION).join(&name);
  arguments.bind("--ro-bind", &specification, &specification_inside);

  for bind in &sandbox.ro_binds {
    arguments.bind_from_cli(
      "--ro-bind",
      &bind.source,
      bind.target.as_deref(),
    )?;
  }
  for bind in &sandbox.binds {
    arguments.bind_from_cli("--bind", &bind.source, bind.target.as_deref())?;
  }

  let tools_outside = scratch.path().join("tools");
  std::fs::create_dir(&tools_outside)?;
  let wanted = tools::binaries()
    .map(|(binary, _)| binary)
    .chain(sandbox.tools.iter().map(String::as_str));
  for tool in wanted {
    link_tool(&tools_outside, tool)?;
  }
  arguments.bind("--ro-bind", &tools_outside, TOOLS);

  arguments.push("--");
  arguments.push(cryl);
  arguments.push("path");
  arguments.push(specification_inside);
  arguments.push("--nosandbox");
  arguments.extend(forwarded(common));

  let status = Command::new(tools::BWRAP)
    .args(arguments.0)
    .stdin(Stdio::null())
    .stdout(Stdio::inherit())
    .stderr(Stdio::inherit())
    .status()?;
  if !status.success() {
    return Err(CrylError::Sandbox(format!(
      "The sandboxed run failed with exit code {:?}",
      status.code()
    )));
  }
  Ok(())
}

/// The arguments of the run inside the sandbox that it shares with this one
fn forwarded(common: &CommonArgs) -> Vec<String> {
  let flags = [
    (common.dry_run, "--dry-run"),
    (common.allow_script, "--allow-script"),
    (common.verbose, "--verbose"),
    (common.very_verbose, "--very-verbose"),
    (common.envsubst, "--envsubst"),
  ];
  flags
    .into_iter()
    .filter(|(set, _)| *set)
    .map(|(_, flag)| flag.to_string())
    .chain([
      format!("--max-steps={}", common.max_steps),
      format!("--max-specification-size={}", common.max_specification_size),
    ])
    .collect()
}

/// Where cryl is inside the sandbox: its own path in the Nix store, or
/// mounted at [`CRYL`] otherwise
fn cryl_inside(arguments: &mut Arguments) -> CrylResult<PathBuf> {
  let exe = std::env::current_exe()?;
  if exe.starts_with(NIX_STORE) {
    return Ok(exe);
  }
  arguments.bind("--ro-bind", &exe, CRYL);
  Ok(PathBuf::from(CRYL))
}

/// Link `tool`, as found on `PATH`, into `directory`. Tools that are not
/// there are left out, and so fail only when a step runs them.
fn link_tool(directory: &Path, tool: &str) -> CrylResult<()> {
  let link = directory.join(tool);
  if link.exists() {
    return Ok(());
  }
  let Ok(found) = which::which(tool) else {
    return Ok(());
  };
  let target = std::fs::canonicalize(&found).unwrap_or(found);
  std::os::unix::fs::symlink(&target, &link).map_err(|error| {
    CrylError::Sandbox(format!("Failed to link the tool {tool}: {error}"))
  })
}

fn canonical_working_directory() -> CrylResult<String> {
  std::env::current_dir()
    .and_then(|path| path.canonicalize())
    .map(|path| path.to_string_lossy().to_string())
    .map_err(|_| CrylError::WorkingDirectory)
}

/// bwrap arguments, built up in order
#[derive(Debug, Default)]
struct Arguments(Vec<OsString>);

impl Arguments {
  fn push(&mut self, argument: impl Into<OsString>) {
    self.0.push(argument.into());
  }

  fn extend<A: Into<OsString>>(
    &mut self,
    arguments: impl IntoIterator<Item = A>,
  ) {
    self.0.extend(arguments.into_iter().map(Into::into));
  }

  fn setenv(&mut self, name: impl Into<OsString>, value: impl Into<OsString>) {
    self.push("--setenv");
    self.push(name);
    self.push(value);
  }

  fn bind(
    &mut self,
    kind: &str,
    source: impl AsRef<Path>,
    target: impl AsRef<Path>,
  ) {
    self.push(kind);
    self.push(source.as_ref());
    self.push(target.as_ref());
  }

  /// A bind from the command line: the source as given, canonical, and the
  /// target the same path unless one is given
  fn bind_from_cli(
    &mut self,
    kind: &str,
    source: &str,
    target: Option<&str>,
  ) -> CrylResult<()> {
    let source = std::fs::canonicalize(source)?;
    let target = target.map(PathBuf::from).unwrap_or_else(|| source.clone());
    self.bind(kind, &source, &target);
    Ok(())
  }
}
