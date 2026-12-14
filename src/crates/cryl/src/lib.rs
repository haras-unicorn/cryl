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

mod common;
pub mod context;
mod manifest;
pub mod steps;
mod versions;

pub use common::*;
