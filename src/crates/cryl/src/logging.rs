//! What cryl logs: one JSON object per event on stderr, with the text of the
//! event in `message`

use cryl::prelude::*;
use tracing_subscriber::EnvFilter;
use tracing_subscriber::fmt::format::Writer;
use tracing_subscriber::fmt::time::FormatTime;

/// Start logging what `filter` lets through, a level like `info` or filters
/// like `cryl=debug,warn`
pub fn init(filter: &str) -> CrylResult<()> {
  let filter = EnvFilter::try_new(filter).map_err(|error| {
    CrylError::Validation(format!("Invalid log filter '{filter}': {error}"))
  })?;
  tracing_subscriber::fmt()
    .json()
    .flatten_event(true)
    .with_timer(UtcTimestamp)
    .with_env_filter(filter)
    .with_writer(std::io::stderr)
    .try_init()
    .map_err(|error| CrylError::Io(std::io::Error::other(error.to_string())))
}

/// The time of an event in UTC, in RFC 3339
struct UtcTimestamp;

impl FormatTime for UtcTimestamp {
  fn format_time(&self, writer: &mut Writer<'_>) -> std::fmt::Result {
    write!(writer, "{}", jiff::Timestamp::now())
  }
}
