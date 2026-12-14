//! The specification a run reads. Each step's arguments live with the step in
//! `steps/`.

use schemars::JsonSchema;
use serde::{Deserialize, Serialize};

use crate::steps::Specified;

/// The steps of a run, in the order they run. The working directory a
/// `working-directory` step moves to stays for the steps after it.
#[derive(Serialize, Deserialize, Debug, JsonSchema)]
pub struct Specification {
  /// Steps to run in order
  pub steps: Vec<Specified>,
}
