//! Steps a specification runs, in the order it lists them, and that the
//! `step` command runs one at a time

pub mod age_key;
pub mod ceph_key;
pub mod copy;
pub mod data;
pub mod env;
pub mod id;
pub mod key;
pub mod key_combine;
pub mod key_split;
pub mod manifest;
pub mod mustache;
pub mod openbao;
pub mod password;
pub mod password_crypt3;
pub mod pin;
pub mod script;
pub mod sops;
pub mod ssh_key;
pub mod text;
mod tls;
pub mod tls_intermediary;
pub mod tls_leaf;
pub mod tls_root;
pub mod wireguard_key;
pub mod working_directory;

pub use crate::common::{Secret, Step, Tracked};

use crate::common::Context;
use crate::common::{CrylError, CrylResult};

/// Declares every step once, by its name and its type, and makes from that
/// list [`Specified`] for specifications and [`Commanded`] for the command
/// line, so the two can not list different steps.
macro_rules! steps {
  ($($name:literal => $variant:ident($step:ty),)*) => {
    /// A step as a specification lists it, named in its `step` field
    #[derive(
      Debug,
      Clone,
      serde::Serialize,
      serde::Deserialize,
      schemars::JsonSchema,
    )]
    #[serde(tag = "step")]
    pub enum Specified {
      $(
        #[doc = concat!("The `", $name, "` step")]
        #[serde(rename = $name)]
        $variant(<$step as Step>::Schema),
      )*
    }

    /// A step as the `step` command names it
    #[derive(Debug, Clone, clap::Subcommand)]
    pub enum Commanded {
      $(
        #[command(name = $name)]
        $variant(<$step as Step>::Command),
      )*
    }

    /// A step made from its specification, which runs and then settles
    /// without being made twice
    pub enum Prepared {
      $(
        #[doc = concat!("The `", $name, "` step")]
        $variant($step),
      )*
    }

    impl Specified {
      /// Make the step from its arguments
      pub fn prepare(self) -> Prepared {
        match self {
          $(Self::$variant(schema) => {
            Prepared::$variant(<$step>::new(schema.into()))
          })*
        }
      }

      /// Run the step, unless it exports and this is a dry run
      pub fn run<C: Context>(
        self,
        context: &C,
        dry_run: bool,
      ) -> CrylResult<()> {
        self.prepare().run(context, dry_run)
      }
    }

    impl Prepared {
      /// Run the step, unless it exports and this is a dry run
      pub fn run<C: Context>(
        &self,
        context: &C,
        dry_run: bool,
      ) -> CrylResult<()> {
        match self {
          $(Self::$variant(step) => run_step($name, step, context, dry_run),)*
        }
      }

      /// Settle the step once all the steps ran, see [`Step::settle`]
      pub fn settle<C: Context>(&self, context: &C) -> CrylResult<()> {
        match self {
          $(Self::$variant(step) => step.settle(context),)*
        }
      }
    }

    impl Commanded {
      /// Run the step
      pub fn run<C: Context>(self, context: &C) -> CrylResult<()> {
        match self {
          $(Self::$variant(command) => {
            let arguments = <$step as Step>::Arguments::try_from(command)
              .map_err(Into::<CrylError>::into)?;
            let step = <$step>::new(arguments);
            run_step($name, &step, context, false)?;
            step.settle(context)
          })*
        }
      }
    }
  };
}

steps! {
  "copy" => Copy(copy::Copy),
  "openbao" => Openbao(openbao::Openbao),
  "working-directory" => WorkingDirectory(working_directory::WorkingDirectory),
  "manifest" => Manifest(Tracked<manifest::Manifest>),
  "text" => Text(Tracked<text::Text>),
  "json" => Json(Tracked<data::Data<data::Json>>),
  "yaml" => Yaml(Tracked<data::Data<data::Yaml>>),
  "toml" => Toml(Tracked<data::Data<data::Toml>>),
  "env" => Env(Tracked<env::Env>),
  "mustache" => Mustache(Tracked<mustache::Mustache>),
  "script" => Script(Tracked<script::Script>),
  "id" => Id(Tracked<id::Id>),
  "key" => Key(Tracked<key::Key>),
  "pin" => Pin(Tracked<pin::Pin>),
  "password" => Password(Tracked<password::Password>),
  "password-crypt-3" => PasswordCrypt3(Tracked<password_crypt3::PasswordCrypt3>),
  "age-key" => AgeKey(Tracked<age_key::AgeKey>),
  "ssh-key" => SshKey(Tracked<ssh_key::SshKey>),
  "wireguard-key" => WireguardKey(Tracked<wireguard_key::WireguardKey>),
  "ceph-key" => CephKey(Tracked<ceph_key::CephKey>),
  "key-split" => KeySplit(Tracked<key_split::KeySplit>),
  "key-combine" => KeyCombine(Tracked<key_combine::KeyCombine>),
  "sops" => Sops(sops::Sops),
  "tls-root" => TlsRoot(Tracked<tls_root::TlsRoot>),
  "tls-intermediary" => TlsIntermediary(Tracked<tls_intermediary::TlsIntermediary>),
  "tls-leaf" => TlsLeaf(Tracked<tls_leaf::TlsLeaf>),
}

fn run_step<S: Step, C: Context>(
  name: &str,
  step: &S,
  context: &C,
  dry_run: bool,
) -> CrylResult<()> {
  if dry_run && step.exports() {
    tracing::info!(step = name, "Skipping the step in a dry run");
    return Ok(());
  }
  tracing::info!(step = name, "Running the step");
  step.run(context)
}

#[cfg(test)]
mod tests {
  use super::*;
  use crate::common::DiskContext;
  use crate::common::TempCurrentDir;
  use serial_test::serial;
  use std::path::Path;

  fn specified(json: &str) -> anyhow::Result<Specified> {
    Ok(serde_json::from_str(json)?)
  }

  #[test]
  fn test_specified_reads_the_step_tag() -> anyhow::Result<()> {
    let step = specified(
      r#"{ "step": "password-crypt-3", "public": "hash", "private": "pass" }"#,
    )?;
    assert!(matches!(step, Specified::PasswordCrypt3(_)));
    Ok(())
  }

  #[test]
  fn test_specified_refuses_unknown_steps() {
    assert!(specified(r#"{ "step": "nebula", "name": "x" }"#).is_err());
  }

  #[test]
  #[serial(working_directory)]
  fn test_dry_run_skips_exports_only() -> anyhow::Result<()> {
    let temp = TempCurrentDir::new()?;
    std::fs::write("file.txt", "content")?;
    let copy = |direction: &str| {
      specified(&format!(
        r#"{{ "step": "copy", "direction": "{direction}",
              "path": "other", "listing": {{ "type": "flat" }} }}"#
      ))
    };

    copy("export")?.run(&DiskContext::default(), true)?;
    assert!(!temp.path().join("other").exists());

    std::fs::create_dir("other")?;
    std::fs::write("other/imported.txt", "imported")?;
    copy("import")?.run(&DiskContext::default(), true)?;
    assert!(Path::new("imported.txt").exists());
    Ok(())
  }
}
