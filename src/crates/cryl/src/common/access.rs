/// Who may read a file a step writes
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Access {
  /// Only the owner (600)
  Private,
  /// Everyone (644)
  Public,
}
