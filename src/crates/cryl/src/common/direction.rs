/// Which way a step moves files across the edge of the working directory
#[derive(
  Debug,
  Clone,
  Copy,
  PartialEq,
  Eq,
  serde::Serialize,
  serde::Deserialize,
  schemars::JsonSchema,
  clap::ValueEnum,
)]
#[serde(rename_all = "kebab-case")]
pub enum Direction {
  /// Into the working directory
  Import,
  /// Out of the working directory
  Export,
}
