//! Running a specification again inside the bubblewrap sandbox, and what the
//! process outside hands over to the one inside

use std::collections::HashMap;
use std::ffi::OsString;
use std::io::Write;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};

use cryl::prelude::*;
use cryl::tools;
use itertools::Itertools;
use serde::{Deserialize, Serialize};

use crate::settings::Settings;

/// Set inside the sandbox to the [`Handoff`] as JSON, which also tells the
/// process that it is inside. Names that start with `CRYL_INTERNAL_` are
/// cryl's own and not settings.
const HANDOFF: &str = "CRYL_INTERNAL_HANDOFF";

/// Where the sandbox has its tools, its only `PATH`
const TOOLS: &str = "/tools";
/// Where the sandbox has the specification
const SPECIFICATION: &str = "/spec";
/// Where the sandbox has cryl when it is not in the Nix store
const CRYL: &str = "/bin/cryl";
/// The Nix store, mounted read only when there is one
const NIX_STORE: &str = "/nix/store";
/// The file system of the root of the sandbox, which is in memory and never
/// in swap. A `tmpfs` can be swapped out, and the kernel refuses to turn that
/// off with `noswap` for a mount that is not made by root.
const ROOT_FILESYSTEM: &str = "ramfs";

/// The bwrap arguments every sandbox starts with, after the root: new
/// namespaces, root in its own user namespace, an empty environment, and empty
/// working, temporary and home directories. All of them are in the root, so
/// they are in memory too.
const STATIC_ARGS: &[&str] = &[
  "--unshare-all",
  "--unshare-user",
  "--uid",
  "0",
  "--gid",
  "0",
  "--clearenv",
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
  "--dir",
  "/tmp",
  "--dir",
  "/home",
  "--dir",
  "/bin",
  "--dir",
  "/work",
  "--chdir",
  "/work",
];

/// What the process outside the sandbox hands to the one inside, because the
/// sandbox has its own working directory and an empty environment
#[derive(Debug, Serialize, Deserialize)]
pub struct Handoff {
  /// The settings, resolved outside
  pub settings: Settings,
  /// The command line cryl was started with, space delimited
  command_line: String,
  /// The canonical working directory cryl was started in
  working_directory: String,
  /// The environment cryl was started with
  environment: HashMap<String, String>,
}

/// What the process outside handed over, when this process is inside the
/// sandbox
pub fn received() -> CrylResult<Option<Handoff>> {
  let Some(handoff) = std::env::var_os(HANDOFF) else {
    return Ok(None);
  };
  let handoff = handoff.into_string().map_err(|_| {
    CrylError::Sandbox(String::from("The handoff is not valid UTF-8"))
  })?;
  Ok(Some(serde_json::from_str(&handoff)?))
}

/// How the user started cryl. Inside the sandbox that is what the process
/// outside handed over.
pub fn invocation(
  handoff: Option<Handoff>,
  specification: Option<SpecificationSource>,
) -> CrylResult<Invocation> {
  Ok(match handoff {
    Some(handoff) => Invocation {
      command_line: handoff.command_line,
      working_directory: handoff.working_directory,
      environment: handoff.environment,
      specification,
    },
    None => Invocation {
      command_line: std::env::args().join(" "),
      working_directory: canonical_working_directory()?,
      environment: std::env::vars().collect(),
      specification,
    },
  })
}

/// Run the specification `content` again inside the sandbox. What the
/// process inside prints goes straight to this process' output.
///
/// The root of the sandbox is a [`ROOT_FILESYSTEM`] that this process mounts
/// in a mount namespace of its own, with `unshare` and `mount`, which needs no
/// root. So whatever the run writes outside of what is bound from the host is
/// in memory, and gone when the namespace ends, also when this process is
/// killed. The specification goes in through a pipe and is never on the disk.
pub fn run(
  settings: &Settings,
  path: Option<&Path>,
  content: &str,
) -> CrylResult<()> {
  tracing::debug!(
    ro_binds = settings.ro_binds.len(),
    binds = settings.binds.len(),
    allow_net = settings.allow_net,
    "Starting the sandbox"
  );
  let work = tempfile::tempdir()?;
  let root = work.path().join("root");
  std::fs::create_dir(&root)?;
  let mut arguments = Bwrap::default();
  arguments.bind("--bind", &root, "/");
  arguments.extend(STATIC_ARGS);
  if settings.allow_net {
    arguments.push("--share-net");
  }
  let handoff = Handoff {
    settings: settings.clone(),
    command_line: std::env::args().join(" "),
    working_directory: canonical_working_directory()?,
    environment: std::env::vars().collect(),
  };
  arguments.setenv(HANDOFF, serde_json::to_string(&handoff)?);
  for name in &settings.env {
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
  let specification_inside = Path::new(SPECIFICATION).join(&name);
  arguments.push("--ro-bind-data");
  arguments.push("0");
  arguments.push(&specification_inside);

  for bind in &settings.ro_binds {
    arguments.bind_from_settings("--ro-bind", bind)?;
  }
  for bind in &settings.binds {
    arguments.bind_from_settings("--bind", bind)?;
  }

  let tools_outside = work.path().join("tools");
  std::fs::create_dir(&tools_outside)?;
  let wanted = tools::binaries()
    .map(|(binary, _)| binary)
    .chain(settings.tools.iter().map(String::as_str));
  for tool in wanted {
    link_tool(&tools_outside, tool)?;
  }
  arguments.bind("--ro-bind", &tools_outside, TOOLS);

  arguments.push("--");
  arguments.push(cryl);
  arguments.push("path");
  arguments.push(specification_inside);

  let mut child = Command::new(tools::UNSHARE)
    .args([
      "--user",
      "--map-root-user",
      "--mount",
      "--",
      tools::SH,
      "-c",
    ])
    .arg(mount_and_exec())
    .arg(tools::SH)
    .arg(&root)
    .arg(tools::BWRAP)
    .args(arguments.0)
    .stdin(Stdio::piped())
    .stdout(Stdio::inherit())
    .stderr(Stdio::inherit())
    .spawn()
    .map_err(|error| {
      CrylError::Sandbox(format!(
        "Failed to start the sandbox with {}: {error}",
        tools::UNSHARE
      ))
    })?;
  let written = match child.stdin.take() {
    Some(mut stdin) => stdin.write_all(content.as_bytes()),
    None => Ok(()),
  };
  let status = child.wait()?;
  if !status.success() {
    return Err(CrylError::Sandbox(format!(
      "The sandboxed run failed with exit code {:?}",
      status.code()
    )));
  }
  Ok(written?)
}

/// The script `sh` runs in the new mount namespace: mount the root on the
/// directory it is given first, then become the command that follows it. They
/// are arguments of the script and not a part of its text, so nothing in them
/// is interpreted by the shell.
fn mount_and_exec() -> String {
  format!(
    "{} -t {ROOT_FILESYSTEM} {ROOT_FILESYSTEM} \"$1\" && shift && exec \"$@\"",
    tools::MOUNT
  )
}

/// Where cryl is inside the sandbox: its own path in the Nix store, or
/// mounted at [`CRYL`] otherwise
fn cryl_inside(arguments: &mut Bwrap) -> CrylResult<PathBuf> {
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

/// A bind mount as a setting has it: the source, and the target when it is not
/// the same path
#[derive(Debug)]
struct BindMount {
  source: String,
  target: Option<String>,
}

impl std::str::FromStr for BindMount {
  type Err = CrylError;

  fn from_str(s: &str) -> Result<Self, Self::Err> {
    let parts = s.split(':').collect::<Vec<_>>();
    match parts.as_slice() {
      [source] => Ok(BindMount {
        source: String::from(*source),
        target: None,
      }),
      [source, target] => Ok(BindMount {
        source: String::from(*source),
        target: Some(String::from(*target)),
      }),
      _ => Err(CrylError::Validation(format!(
        "Invalid bind mount '{s}'. Use 'path' or 'source:target'"
      ))),
    }
  }
}

/// bwrap arguments, built up in order
#[derive(Debug, Default)]
struct Bwrap(Vec<OsString>);

impl Bwrap {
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

  /// A bind from a setting: the source canonical, and the target the same
  /// path unless one is given
  fn bind_from_settings(&mut self, kind: &str, bind: &str) -> CrylResult<()> {
    let BindMount { source, target } = bind.parse()?;
    let source = std::fs::canonicalize(source)?;
    let target = target.map(PathBuf::from).unwrap_or_else(|| source.clone());
    self.bind(kind, &source, &target);
    Ok(())
  }
}
