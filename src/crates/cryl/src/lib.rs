//! cryl - Secret generation tool
//!
//! Runs the steps of a specification that import, generate and export
//! secrets. A [`Specification`](schema::Specification) lists
//! [`Specified`](steps::Specified) steps, and each runs in a
//! [`Context`](context::Context), which [`DiskContext`](context::DiskContext)
//! implements on disk. `use cryl::prelude::*` brings in what that takes.

#![deny(unsafe_code)]
#![deny(
  clippy::unwrap_used,
  clippy::expect_used,
  clippy::panic,
  clippy::unreachable
)]
#![deny(clippy::arithmetic_side_effects)]
#![deny(clippy::todo)]
#![deny(clippy::allow_attributes_without_reason)]

mod common;
pub mod schema;
pub mod steps;
pub mod tools;

pub use common::{
  Access, CrylError, CrylResult, Direction, DirectoryListing, Format,
  MultiCrylError, Name, TlsAlgorithm, TlsDigest, deserialize, serialize,
};
pub use common::{context, state};

/// What running steps takes, for `use cryl::prelude::*`
pub mod prelude {
  pub use crate::common::Renewal;
  pub use crate::common::{
    Access, CrylError, CrylResult, Direction, DirectoryListing, Format,
    deserialize,
  };
  pub use crate::common::{
    Context, DiskContext, Invocation, SpecificationSource,
  };
  pub use crate::schema::Specification;
  pub use crate::steps::{Commanded, Prepared, Specified, Step};
}
