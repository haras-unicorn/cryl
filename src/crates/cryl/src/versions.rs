//! Tool version information
//!
//! This module contains version information for all external tools used by cryl.
//! During the Nix build process, this file is automatically patched to include
//! the actual versions of tools from the build environment.

use std::collections::HashMap;

/// Get the version of cryl itself
pub fn cryl_version() -> &'static str {
  env!("CARGO_PKG_VERSION")
}

/// Get version information for all tools as a HashMap
pub fn tool_versions() -> HashMap<&'static str, &'static str> {
  let mut versions = HashMap::new();

  // These are development defaults - they get patched during Nix build
  versions.insert("age", "dev");
  versions.insert("sops", "dev");
  versions.insert("nebula", "dev");
  versions.insert("openssl", "dev");
  versions.insert("mkpasswd", "dev");
  versions.insert("openssh", "dev");
  versions.insert("wireguard-tools", "dev");
  versions.insert("vault", "dev");
  versions.insert("vault-medusa", "dev");
  versions.insert("libargon2", "dev");
  versions.insert("ssss", "dev");
  versions.insert("cockroachdb", "dev");
  versions.insert("bubblewrap", "dev");
  versions.insert("nushell", "dev");
  versions.insert("ceph", "dev");

  versions
}

/// Get the binaries each tool provides, keyed by the name used in
/// [`tool_versions`]
pub fn tool_binaries() -> HashMap<&'static str, &'static [&'static str]> {
  let mut binaries: HashMap<&'static str, &'static [&'static str]> =
    HashMap::new();

  binaries.insert("age", &["age", "age-keygen"]);
  binaries.insert("sops", &["sops"]);
  binaries.insert("nebula", &["nebula", "nebula-cert"]);
  binaries.insert("openssl", &["openssl"]);
  binaries.insert("mkpasswd", &["mkpasswd"]);
  binaries.insert("openssh", &["ssh-keygen"]);
  binaries.insert("wireguard-tools", &["wg"]);
  binaries.insert("vault", &["vault"]);
  binaries.insert("vault-medusa", &["medusa"]);
  binaries.insert("libargon2", &["argon2"]);
  binaries.insert("ssss", &["ssss-split", "ssss-combine"]);
  binaries.insert("cockroachdb", &["cockroach"]);
  binaries.insert("bubblewrap", &["bwrap"]);
  binaries.insert("nushell", &["nu"]);
  binaries.insert("ceph", &["ceph-authtool"]);

  binaries
}

/// Get the names of all the tools to look up on `PATH`: every tool and every
/// binary it provides, sorted and without duplicates
pub fn tool_names() -> Vec<&'static str> {
  let mut names = tool_versions()
    .keys()
    .copied()
    .chain(tool_binaries().into_values().flatten().copied())
    .collect::<Vec<_>>();
  names.sort_unstable();
  names.dedup();
  names
}

/// Get version for a specific tool or for a binary a tool provides
pub fn tool_version(tool: &str) -> Option<&'static str> {
  let versions = tool_versions();
  if let Some(version) = versions.get(tool).copied() {
    return Some(version);
  }

  tool_binaries()
    .into_iter()
    .find(|(_, binaries)| binaries.contains(&tool))
    .and_then(|(package, _)| versions.get(package).copied())
}

#[cfg(test)]
mod tests {
  use super::*;

  #[test]
  fn test_cryl_version() {
    let version = cryl_version();
    assert!(!version.is_empty());
    // Should be a semver-like string
    assert!(version.contains('.'));
  }

  #[test]
  fn test_tool_versions() {
    let versions = tool_versions();
    assert!(!versions.is_empty());
    assert!(versions.contains_key("openssl"));
    assert!(versions.contains_key("age"));
  }

  #[test]
  fn test_tool_version() {
    assert!(tool_version("openssl").is_some());
    assert!(tool_version("nonexistent").is_none());
  }

  #[test]
  fn test_tool_versions_contain_ceph() {
    assert!(tool_versions().contains_key("ceph"));
  }

  #[test]
  fn test_tool_binaries_cover_exactly_the_tool_versions() {
    let versions = tool_versions();
    let binaries = tool_binaries();
    assert_eq!(versions.len(), binaries.len());
    for tool in versions.keys() {
      assert!(binaries.contains_key(tool), "{tool} has no binaries");
    }
  }

  #[test]
  fn test_tool_version_by_binary() {
    assert!(tool_version("ssh-keygen").is_some());
    assert_eq!(tool_version("ssh-keygen"), tool_version("openssh"));
    assert_eq!(tool_version("ceph-authtool"), tool_version("ceph"));
    assert_eq!(tool_version("wg"), tool_version("wireguard-tools"));
  }

  #[test]
  fn test_tool_names_contain_tools_and_binaries_once() {
    let names = tool_names();
    assert!(names.contains(&"openssh"));
    assert!(names.contains(&"ssh-keygen"));
    assert!(names.contains(&"ceph-authtool"));
    assert_eq!(names.iter().filter(|name| **name == "openssl").count(), 1);
  }
}
