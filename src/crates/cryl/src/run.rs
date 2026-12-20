//! Running specifications and single steps

use std::io::Read;
use std::path::Path;

use cryl::prelude::*;
use cryl::state::{State, StateFile, normalize_key};

use crate::logging;
use crate::sandbox;
use crate::settings::{Given, Settings};

/// Print the JSON Schema of specifications, indented when `pretty`
pub fn print_schema(pretty: bool) -> CrylResult<()> {
  let schema = schemars::schema_for!(Specification);
  let text = if pretty {
    serde_json::to_string_pretty(&schema)?
  } else {
    serde_json::to_string(&schema)?
  };
  println!("{text}");
  Ok(())
}

/// Run the specification in the file at `path`, in the format of its
/// extension
pub fn run_from_path(path: &Path, given: &Given) -> CrylResult<()> {
  let format = Format::detect_from_path(path)?;
  let content = std::fs::read_to_string(path)?;
  run(content, format, Some(path), given)
}

/// Run the specification on stdin, in `format`
pub fn run_from_stdin(format: Format, given: &Given) -> CrylResult<()> {
  let mut content = String::new();
  std::io::stdin().read_to_string(&mut content)?;
  run(content, format, None, given)
}

/// Run one step given on the command line, here and without the sandbox
pub fn run_commanded(step: Commanded) -> CrylResult<()> {
  logging::init(&Settings::resolve(&Given::default())?.log)?;
  let invocation = sandbox::invocation(sandbox::received()?, None)?;
  step.run(&DiskContext::new(true, invocation))
}

/// Mark the secret `secret` in the state file `state` as leaked, so the
/// next run that makes it replaces it. The secret is named the way the state
/// file names it, which is relative to the state file.
pub fn leak(
  state: &Path,
  format: Option<Format>,
  secret: &str,
) -> CrylResult<()> {
  logging::init(&Settings::resolve(&Given::default())?.log)?;
  let context = DiskContext::default();
  let file = StateFile::new(state.to_path_buf(), format);
  let secret = normalize_key(secret);
  let mut state = State::load(&context, &file)?;
  state.leak(&secret)?;
  state.store(&context, &file)?;
  tracing::info!(secret, "Marked the secret as leaked");
  Ok(())
}

/// Check the specification, and run its steps here, or in the sandbox unless
/// it is turned off or this already is the sandbox. Inside the sandbox the
/// settings are the ones that were resolved outside it.
fn run(
  content: String,
  format: Format,
  path: Option<&Path>,
  given: &Given,
) -> CrylResult<()> {
  let handoff = sandbox::received()?;
  let settings = match &handoff {
    Some(handoff) => handoff.settings.clone(),
    None => Settings::resolve(given)?,
  };
  logging::init(&settings.log)?;

  if content.len() > settings.max_specification_size {
    return Err(CrylError::Validation(format!(
      "Specification size ({} bytes) exceeds maximum allowed ({} bytes)",
      content.len(),
      settings.max_specification_size
    )));
  }
  let specification = parse(&content, format, settings.envsubst)?;
  if specification.steps.len() > settings.max_steps {
    return Err(CrylError::Validation(format!(
      "Step count ({}) exceeds maximum allowed ({})",
      specification.steps.len(),
      settings.max_steps
    )));
  }

  if handoff.is_none() && !settings.nosandbox {
    return sandbox::run(&settings, path, &content);
  }

  tracing::info!(
    steps = specification.steps.len(),
    dry_run = settings.dry_run,
    "Running the specification"
  );
  let invocation = sandbox::invocation(
    handoff,
    Some(SpecificationSource { content, format }),
  )?;
  let context = DiskContext::new(settings.allow_script, invocation);
  let start = context.current_directory()?;
  let state = specification.state.map(|state| state.in_directory(&start));
  let context = context.with_state(state);
  let mut prepared = Vec::new();
  for step in specification.steps {
    let step = step.prepare();
    step.run(&context, settings.dry_run)?;
    prepared.push(step);
  }
  context.enter(&start)?;
  for step in &prepared {
    step.settle(&context)?;
  }
  Ok(())
}

/// Read a specification. With `envsubst`, `$NAME` and `${NAME}` are replaced
/// with environment variables first.
fn parse(
  content: &str,
  format: Format,
  envsubst: bool,
) -> CrylResult<Specification> {
  if !envsubst {
    return deserialize(content, format);
  }
  let mut substituted = content.to_string();
  for (key, value) in std::env::vars() {
    substituted = substituted
      .replace(&format!("${{{key}}}"), &value)
      .replace(&format!("${key}"), &value);
  }
  deserialize(&substituted, format)
}
