//! The external tools cryl runs, and the packages that provide them.
//!
//! This is the one list of them: steps run the binaries named here, the
//! sandbox links them in, and the manifest records their versions. The Nix
//! build replaces every `"dev"` version below with the version of the package
//! it wraps cryl with, see `src/nix/packages.nix`, so keep each `package` call
//! on one line.

/// Generates age keys
pub const AGE_KEYGEN: &str = "age-keygen";
/// Hashes passwords with argon2
pub const ARGON2: &str = "argon2";
/// The OpenBao CLI
pub const BAO: &str = "bao";
/// Bubblewrap, the sandbox
pub const BWRAP: &str = "bwrap";
/// Generates Ceph keys
pub const CEPH_AUTHTOOL: &str = "ceph-authtool";
/// Imports and exports OpenBao KV trees
pub const MEDUSA: &str = "medusa";
/// Hashes passwords in the crypt(3) format
pub const MKPASSWD: &str = "mkpasswd";
/// Mounts the root of the sandbox
pub const MOUNT: &str = "mount";
/// Nushell, runs scripts
pub const NU: &str = "nu";
/// Makes keys, requests, certificates and random bytes
pub const OPENSSL: &str = "openssl";
/// Encrypts secrets files
pub const SOPS: &str = "sops";
/// Runs the script that mounts the root of the sandbox and starts it
pub const SH: &str = "sh";
/// Generates SSH keys
pub const SSH_KEYGEN: &str = "ssh-keygen";
/// Rebuilds a secret from Shamir shares
pub const SSSS_COMBINE: &str = "ssss-combine";
/// Splits a secret into Shamir shares
pub const SSSS_SPLIT: &str = "ssss-split";
/// Makes the mount namespace of the sandbox, without root
pub const UNSHARE: &str = "unshare";
/// Generates WireGuard keys
pub const WG: &str = "wg";

/// A package that provides some of the tools
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Package {
  /// Its name in nixpkgs
  pub name: &'static str,
  /// Its version, `dev` outside the Nix build
  pub version: &'static str,
  /// The tools it provides
  pub binaries: &'static [&'static str],
}

const fn package(
  name: &'static str,
  version: &'static str,
  binaries: &'static [&'static str],
) -> Package {
  Package {
    name,
    version,
    binaries,
  }
}

/// Every package cryl runs tools of
pub const PACKAGES: &[Package] = &[
  package("age", "dev", &[AGE_KEYGEN]),
  package("bash", "dev", &[SH]),
  package("bubblewrap", "dev", &[BWRAP]),
  package("ceph", "dev", &[CEPH_AUTHTOOL]),
  package("libargon2", "dev", &[ARGON2]),
  package("mkpasswd", "dev", &[MKPASSWD]),
  package("mount", "dev", &[MOUNT]),
  package("nushell", "dev", &[NU]),
  package("openbao", "dev", &[BAO]),
  package("openssh", "dev", &[SSH_KEYGEN]),
  package("openssl", "dev", &[OPENSSL]),
  package("sops", "dev", &[SOPS]),
  package("ssss", "dev", &[SSSS_SPLIT, SSSS_COMBINE]),
  package("util-linux", "dev", &[UNSHARE]),
  package("vault-medusa", "dev", &[MEDUSA]),
  package("wireguard-tools", "dev", &[WG]),
];

/// The version of cryl itself
pub fn cryl_version() -> &'static str {
  env!("CARGO_PKG_VERSION")
}

/// Every tool, with the package that provides it
pub fn binaries() -> impl Iterator<Item = (&'static str, &'static Package)> {
  PACKAGES.iter().flat_map(|package| {
    package
      .binaries
      .iter()
      .map(move |binary| (*binary, package))
  })
}

#[cfg(test)]
mod tests {
  use super::*;

  #[test]
  fn test_cryl_version() {
    assert!(cryl_version().contains('.'));
  }

  #[test]
  fn test_binaries_are_listed_once() {
    let mut names = binaries().map(|(binary, _)| binary).collect::<Vec<_>>();
    let count = names.len();
    names.sort_unstable();
    names.dedup();
    assert_eq!(names.len(), count);
    assert!(names.contains(&OPENSSL));
  }

  #[test]
  fn test_binaries_know_their_package() {
    let package_of = |name| {
      binaries()
        .find(|(binary, _)| *binary == name)
        .map(|(_, package)| package.name)
    };
    assert_eq!(package_of(SSH_KEYGEN), Some("openssh"));
    assert_eq!(package_of(SSSS_COMBINE), Some("ssss"));
    assert_eq!(package_of("nonexistent"), None);
  }
}
