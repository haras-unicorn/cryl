//! OpenSSL configurations for the TLS steps

/// Key algorithm of a TLS key
#[derive(
  Debug,
  Clone,
  Copy,
  Default,
  PartialEq,
  Eq,
  serde::Serialize,
  serde::Deserialize,
  schemars::JsonSchema,
  clap::ValueEnum,
)]
#[serde(rename_all = "lowercase")]
pub enum TlsAlgorithm {
  /// Elliptic curve with the prime256v1 curve
  #[default]
  Ec,
  /// RSA with 4096 bits
  Rsa,
}

impl TlsAlgorithm {
  /// The algorithm name for `openssl genpkey`
  pub fn name(&self) -> &'static str {
    match self {
      TlsAlgorithm::Ec => "EC",
      TlsAlgorithm::Rsa => "RSA",
    }
  }

  /// The `-pkeyopt` option for `openssl genpkey`
  pub fn pkeyopt(&self) -> &'static str {
    match self {
      TlsAlgorithm::Ec => "ec_paramgen_curve:prime256v1",
      TlsAlgorithm::Rsa => "rsa_keygen_bits:4096",
    }
  }

  /// Key usage of leaf certificates
  pub fn leaf_key_usage(&self) -> &'static str {
    match self {
      TlsAlgorithm::Ec => "critical,digitalSignature",
      TlsAlgorithm::Rsa => "critical,digitalSignature,keyEncipherment",
    }
  }
}

/// `basicConstraints` of a CA certificate. A negative `pathlen` allows any
/// number of CAs below it.
pub fn build_basic_constraints(pathlen: i32) -> String {
  if pathlen < 0 {
    "critical,CA:true".to_string()
  } else {
    format!("critical,CA:true,pathlen:{pathlen}")
  }
}

/// Configuration of a root CA certificate
pub fn build_root_config(
  common_name: &str,
  organization: &str,
  basic_constraints: &str,
) -> String {
  format!(
    r#"[req]
default_md = sha256
distinguished_name = dn
x509_extensions = ext
prompt = no

[dn]
CN = {common_name}
O = {organization}

[ext]
basicConstraints = {basic_constraints}
keyUsage = critical,keyCertSign,cRLSign
subjectKeyIdentifier = hash
"#
  )
}

/// Configuration of an intermediary CA request
pub fn build_intermediary_request_config(
  common_name: &str,
  organization: &str,
) -> String {
  format!(
    r#"[req]
default_md = sha256
distinguished_name = dn
x509_extensions = ext
prompt = no

[dn]
CN = {common_name}
O = {organization}

[ext]
keyUsage = critical,keyCertSign,cRLSign
subjectKeyIdentifier = hash
"#
  )
}

/// Configuration of an intermediary CA certificate: its request
/// configuration with the CA extensions
pub fn build_intermediary_final_config(
  request_config: &str,
  basic_constraints: &str,
) -> String {
  format!(
    r#"{request_config}
basicConstraints = {basic_constraints}
authorityKeyIdentifier = keyid,issuer
"#
  )
}

/// Configuration of a leaf certificate request. SANs that parse as IP
/// addresses become IP SANs, the rest DNS SANs.
pub fn build_leaf_request_config(
  common_name: &str,
  organization: &str,
  sans: &[String],
  key_usage: &str,
) -> String {
  let (ip_sans, dns_sans): (Vec<&String>, Vec<&String>) = sans
    .iter()
    .filter(|san| !san.trim().is_empty())
    .partition(|san| san.trim().parse::<std::net::IpAddr>().is_ok());
  let lines = |kind: &str, sans: Vec<&String>| {
    sans
      .iter()
      .enumerate()
      .map(|(index, san)| {
        format!("{kind}.{} = {}", index.saturating_add(1), san.trim())
      })
      .collect::<Vec<_>>()
      .join("\n")
  };
  let dns_lines = lines("DNS", dns_sans);
  let ip_lines = lines("IP", ip_sans);

  format!(
    r#"[req]
default_md = sha256
distinguished_name = dn
req_extensions = ext
prompt = no

[dn]
CN = {common_name}
O = {organization}

[sans]
{dns_lines}
{ip_lines}

[ext]
keyUsage = {key_usage}
extendedKeyUsage = serverAuth,clientAuth
subjectAltName = @sans
subjectKeyIdentifier = hash
"#
  )
}

/// Configuration of a leaf certificate: its request configuration with the
/// extensions of a certificate that is not a CA
pub fn build_leaf_final_config(request_config: &str) -> String {
  format!(
    r#"{request_config}
basicConstraints = critical,CA:false
authorityKeyIdentifier = keyid,issuer
"#
  )
}

#[cfg(test)]
mod tests {
  use super::*;

  #[test]
  fn test_basic_constraints() {
    assert_eq!(build_basic_constraints(-1), "critical,CA:true");
    assert_eq!(build_basic_constraints(2), "critical,CA:true,pathlen:2");
  }

  #[test]
  fn test_leaf_request_config_splits_sans() {
    let sans = ["example.com", " 10.0.0.1 ", "www.example.com", "::1", ""]
      .map(String::from);
    let config = build_leaf_request_config("cn", "org", &sans, "usage");
    assert!(config.contains(
      "[sans]\nDNS.1 = example.com\nDNS.2 = www.example.com\nIP.1 = 10.0.0.1\nIP.2 = ::1\n"
    ));
    assert!(config.contains("keyUsage = usage"));
  }
}
