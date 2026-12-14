//! cryl - Secret generation tool
//!
//! A high-performance, sandboxed CLI tool for generating, encrypting, and
//! managing infrastructure secrets.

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
#![allow(
  clippy::too_many_arguments,
  reason = "Leaving for a future refactor with importer/exporter/generator traits"
)]

mod common;
mod exporters;
mod generators;
mod importers;
pub mod steps;

pub use common::*;
pub use exporters::*;
pub use generators::*;
pub use importers::*;
