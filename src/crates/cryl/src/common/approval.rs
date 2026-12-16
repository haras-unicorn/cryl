//! What the NSA approves, and the warning for what it does not. Its
//! guidance is CNSA 2.0, the post-quantum suite, and CNSA 1.0, the classical
//! one it still accepts in the meantime. An algorithm that neither suite
//! lists stays available, so cryl can talk to old servers, but it warns.

/// Warn that `step` uses `algorithm`, which neither CNSA 2.0 nor CNSA 1.0
/// approves, and say with `advice` what to use instead
pub fn warn_unapproved(step: &str, algorithm: &str, advice: &str) {
  tracing::warn!(
    step,
    algorithm,
    advice,
    "The algorithm is not approved by the NSA, in neither CNSA 2.0 nor CNSA 1.0"
  );
}
