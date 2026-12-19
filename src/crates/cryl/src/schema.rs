//! The specification a run reads. Each step's arguments live with the step in
//! `steps/`.

use schemars::JsonSchema;
use serde::{Deserialize, Serialize};

use crate::common::StateFile;
use crate::steps::Specified;

/// The steps of a run, in the order they run. The working directory a
/// `working-directory` step moves to stays for the steps after it.
#[derive(Serialize, Deserialize, Debug, JsonSchema)]
pub struct Specification {
  /// The state file of the steps that make secrets and do not name their
  /// own, relative to the directory the run starts in, so it is one file for
  /// the whole run wherever `working-directory` goes. Cryl reads the file
  /// before such a step and writes it after, so import it before the first
  /// step and export it after the last to keep it from run to run.
  #[serde(default, skip_serializing_if = "Option::is_none")]
  pub state: Option<StateFile>,
  /// Steps to run in order
  pub steps: Vec<Specified>,
}
