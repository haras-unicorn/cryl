#[cfg(test)]
mod test {
  use std::{
    path::{Path, PathBuf},
    process::Command,
    time::{Duration, Instant},
  };
  use tempfile::TempDir;
  use testcontainers::{
    ContainerAsync, GenericImage, ImageExt, core::IntoContainerPort,
    runners::AsyncRunner,
  };
  use tokio::net::TcpStream;

  /// File system types that keep their files in memory
  const MEMORY_FILESYSTEMS: &[&str] = &["tmpfs", "ramfs"];

  /// The type of the file system `path` is on, from the mount table
  fn filesystem_type(path: &Path) -> anyhow::Result<String> {
    let canonical = path.canonicalize()?;
    let mounts = std::fs::read_to_string("/proc/self/mountinfo")?;
    mounts
      .lines()
      .filter_map(|line| {
        let (mount, filesystem) = line.split_once(" - ")?;
        let mount_point = Path::new(mount.split(' ').nth(4)?);
        let filesystem = filesystem.split(' ').next()?;
        canonical
          .starts_with(mount_point)
          .then(|| (mount_point.components().count(), filesystem.to_string()))
      })
      .max_by_key(|(depth, _)| *depth)
      .map(|(_, filesystem)| filesystem)
      .ok_or_else(|| anyhow::anyhow!("{} is on no mount", path.display()))
  }

  /// Tests keep their temporary files, which hold keys, in memory. Every
  /// temporary directory follows `TMPDIR`, so that is what sets it.
  #[test]
  fn test_temporary_files_are_in_memory() -> anyhow::Result<()> {
    let temp = TempDir::new()?;
    let filesystem = filesystem_type(temp.path())?;
    assert!(
      MEMORY_FILESYSTEMS.contains(&filesystem.as_str()),
      "{} is on {filesystem}, not in memory. Run the tests with \
       TMPDIR=/dev/shm",
      temp.path().display()
    );
    Ok(())
  }

  pub async fn openbao_container(
    root_token: &str,
  ) -> anyhow::Result<ContainerAsync<GenericImage>> {
    let container = GenericImage::new("openbao/openbao", "2.7.2")
      .with_exposed_port(8200.tcp())
      .with_env_var("BAO_DEV_ROOT_TOKEN_ID", root_token)
      .start()
      .await?;

    let host_port = container.get_host_port_ipv4(8200.tcp()).await?;
    let addr = format!("127.0.0.1:{}", host_port);

    let start = Instant::now();
    let timeout = Duration::from_secs(30);

    loop {
      match TcpStream::connect(&addr).await {
        Ok(_) => break,
        Err(_) if start.elapsed() < timeout => {
          tokio::time::sleep(Duration::from_millis(100)).await;
          continue;
        }
        Err(e) => {
          return Err(anyhow::anyhow!(
            "OpenBao port never became reachable: {}\n{}",
            e,
            container_logs(&container).await
          ));
        }
      }
    }

    let address = format!("http://{}", addr);
    let client = reqwest::Client::new();
    let health_timeout = Duration::from_secs(10);

    loop {
      match client
        .get(format!("{}/v1/sys/health", address))
        .timeout(health_timeout)
        .send()
        .await
      {
        Ok(resp) if resp.status().is_success() => break,
        _ if start.elapsed() < timeout => {
          tokio::time::sleep(Duration::from_millis(500)).await;
          continue;
        }
        _ => {
          return Err(anyhow::anyhow!(
            "OpenBao health check never passed\n{}",
            container_logs(&container).await
          ));
        }
      }
    }

    #[allow(unsafe_code, reason = "Tested in serial tests")]
    unsafe {
      std::env::set_var("VAULT_ADDR", &address);
      std::env::set_var("VAULT_TOKEN", root_token);
      std::env::set_var("VAULT_SKIP_VERIFY", "true");
    }

    Command::new("bao")
      .args(["secrets", "enable", "-path=kv", "kv-v2"])
      .output()?;

    Ok(container)
  }

  async fn container_logs(container: &ContainerAsync<GenericImage>) -> String {
    let stdout = container.stdout_to_vec().await.unwrap_or_default();
    let stderr = container.stderr_to_vec().await.unwrap_or_default();
    format!(
      "container stdout:\n{}\ncontainer stderr:\n{}",
      String::from_utf8_lossy(&stdout),
      String::from_utf8_lossy(&stderr)
    )
  }

  pub struct TempCurrentDir {
    dir: TempDir,
    cwd: PathBuf,
  }

  impl TempCurrentDir {
    pub fn new() -> std::io::Result<Self> {
      let dir = TempDir::new()?;
      let cwd = std::env::current_dir()?;
      std::env::set_current_dir(dir.path())?;
      Ok(Self { dir, cwd })
    }

    pub fn path(&self) -> &Path {
      self.dir.path()
    }
  }

  impl Drop for TempCurrentDir {
    fn drop(&mut self) {
      if let Err(error) = std::env::set_current_dir(&self.cwd) {
        eprintln!("Failed to restore cwd: {error}");
      }
    }
  }
}

#[cfg(test)]
pub use test::*;
