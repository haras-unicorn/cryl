//! Which files a step reads: a [`DirectoryListing`] names them, and reading
//! them is resolving the listing and then reading what it names. Resolving is
//! the same for every place files come from, a directory on disk or a
//! [`Node`] tree of values.

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

use super::{CrylError, CrylResult, relative_inside};

/// Which files of a directory, or of a tree of values, a step reads
#[derive(
  Debug,
  Clone,
  PartialEq,
  Eq,
  serde::Serialize,
  serde::Deserialize,
  schemars::JsonSchema,
)]
#[serde(rename_all = "lowercase", tag = "type", content = "value")]
pub enum DirectoryListing {
  /// The files of the directory, without its subdirectories
  Flat,
  /// The files of the directory and of its subdirectories, recursively
  Deep,
  /// These files. It is an error if one is missing.
  List(Vec<PathBuf>),
  /// The files in the values, under the keys. It is an error if one is
  /// missing.
  Map(BTreeMap<String, PathBuf>),
}

/// How far into a directory a listing looks
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Depth {
  /// Only the files of the directory itself
  Flat,
  /// The files of the directory and of all its subdirectories
  Deep,
}

/// A file a listing names
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord)]
pub struct Listed {
  /// What the step calls the file
  pub name: Name,
  /// Where the file is, relative to the root of the listing and inside it
  pub path: PathBuf,
}

/// What a step calls a listed file: its path, which each step turns into a
/// name of its own, or the key a map listing gives it
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord)]
pub enum Name {
  /// The path of the file, relative to the root of the listing
  Path(PathBuf),
  /// The key of a map listing
  Given(String),
}

/// A tree of files as a value, the way OpenBao and the formats have it: a
/// string is a file, and a table of them is a directory
#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
#[serde(untagged)]
pub enum Node {
  /// A file and its content
  File(String),
  /// A directory and what is in it, by name
  Directory(BTreeMap<String, Node>),
}

impl DirectoryListing {
  /// How far the directory has to be walked to resolve the listing. Lists
  /// and maps name their files themselves, so they need no walk.
  pub fn walks(&self) -> Option<Depth> {
    match self {
      Self::Flat => Some(Depth::Flat),
      Self::Deep => Some(Depth::Deep),
      Self::List(_) | Self::Map(_) => None,
    }
  }

  /// The files the listing names, sorted. `walked` is what walking the root
  /// as deep as [`DirectoryListing::walks`] says found, as paths relative to
  /// the root. Listed paths have to be relative and stay inside the root.
  pub fn resolve(&self, walked: Vec<PathBuf>) -> CrylResult<Vec<Listed>> {
    let mut listed = match self {
      Self::Flat | Self::Deep => walked
        .into_iter()
        .map(|path| {
          let path = relative_inside(&path)?;
          Ok(Listed {
            name: Name::Path(path.clone()),
            path,
          })
        })
        .collect::<CrylResult<Vec<_>>>()?,
      Self::List(paths) => paths
        .iter()
        .map(|path| {
          let path = relative_inside(path)?;
          Ok(Listed {
            name: Name::Path(path.clone()),
            path,
          })
        })
        .collect::<CrylResult<Vec<_>>>()?,
      Self::Map(map) => map
        .iter()
        .map(|(key, path)| {
          Ok(Listed {
            name: Name::Given(key.clone()),
            path: relative_inside(path)?,
          })
        })
        .collect::<CrylResult<Vec<_>>>()?,
    };
    listed.sort();
    Ok(listed)
  }
}

impl Name {
  /// The name as one string: a path with `separator` between its parts, or
  /// the given key as it is
  pub fn joined(&self, separator: &str) -> String {
    match self {
      Self::Path(path) => path
        .iter()
        .map(|part| part.to_string_lossy())
        .collect::<Vec<_>>()
        .join(separator),
      Self::Given(key) => key.clone(),
    }
  }

  /// The name as a relative path that stays inside its directory: a path as
  /// it is, and a given key split at its `/`
  pub fn to_path(&self) -> CrylResult<PathBuf> {
    match self {
      Self::Path(path) => relative_inside(path),
      Self::Given(key) => relative_inside(Path::new(key)),
    }
  }
}

impl Node {
  /// An empty directory
  pub fn directory() -> Self {
    Self::Directory(BTreeMap::new())
  }

  /// Read the files `listing` names in this directory. A listed file that is
  /// missing is an error unless `allow_fail` is on.
  pub fn list(
    &self,
    listing: &DirectoryListing,
    allow_fail: bool,
  ) -> CrylResult<Vec<(Listed, Vec<u8>)>> {
    let tree = self.files();
    let walked = match listing.walks() {
      Some(Depth::Deep) => tree.keys().cloned().collect(),
      Some(Depth::Flat) => tree
        .keys()
        .filter(|path| path.components().count() == 1)
        .cloned()
        .collect(),
      None => Vec::new(),
    };
    let mut files = Vec::new();
    for listed in listing.resolve(walked)? {
      match tree.get(&listed.path) {
        Some(content) => {
          let content = content.as_bytes().to_vec();
          files.push((listed, content));
        }
        None if allow_fail => {}
        None => return Err(CrylError::DirectoryListing(listed.path)),
      }
    }
    Ok(files)
  }

  /// Put a file at `path` in this directory, with the directories on the way
  pub fn insert(&mut self, path: &Path, content: String) -> CrylResult<()> {
    let parts = relative_inside(path)?
      .iter()
      .map(|part| part.to_string_lossy().to_string())
      .collect::<Vec<_>>();
    let Some((file, directories)) = parts.split_last() else {
      return Err(not_in_a_directory(path));
    };
    let mut current = self;
    for directory in directories {
      let Self::Directory(entries) = current else {
        return Err(not_in_a_directory(path));
      };
      current = entries
        .entry(directory.clone())
        .or_insert_with(Self::directory);
    }
    let Self::Directory(entries) = current else {
      return Err(not_in_a_directory(path));
    };
    if let Some(Self::Directory(_)) = entries.get(file) {
      return Err(not_in_a_directory(path));
    }
    entries.insert(file.clone(), Self::File(content));
    Ok(())
  }

  /// Every file by its whole path. A name with a `/` in it is a path too, so
  /// a directory and a flat key like `secrets/api-key.txt`, which is what
  /// `bao kv put` makes, are the same file.
  fn files(&self) -> BTreeMap<PathBuf, &str> {
    let mut files = BTreeMap::new();
    self.files_into(Path::new(""), &mut files);
    files
  }

  fn files_into<'a>(
    &'a self,
    prefix: &Path,
    files: &mut BTreeMap<PathBuf, &'a str>,
  ) {
    match self {
      Self::File(content) if !prefix.as_os_str().is_empty() => {
        files.insert(prefix.to_path_buf(), content);
      }
      Self::File(_) => {}
      Self::Directory(entries) => {
        for (name, node) in entries {
          node.files_into(&prefix.join(name), files);
        }
      }
    }
  }
}

fn not_in_a_directory(path: &Path) -> CrylError {
  CrylError::Validation(format!(
    "{} can not be a file of the tree, because it is empty or something on \
     the way to it is a file",
    path.display()
  ))
}

#[cfg(test)]
mod tests {
  use super::*;

  fn paths(names: &[&str]) -> Vec<PathBuf> {
    names.iter().map(PathBuf::from).collect()
  }

  fn listed(name: Name, path: &str) -> Listed {
    Listed {
      name,
      path: PathBuf::from(path),
    }
  }

  #[test]
  fn test_a_key_with_slashes_is_a_path_in_the_tree() -> anyhow::Result<()> {
    let tree: Node = serde_yaml::from_str(
      "top: a\nsecrets/api-key.txt: b\nsub:\n  deeper/file: c\n",
    )?;

    let names = |listing| -> anyhow::Result<Vec<String>> {
      Ok(
        tree
          .list(&listing, false)?
          .into_iter()
          .map(|(listed, _)| listed.name.joined("/"))
          .collect(),
      )
    };

    assert_eq!(
      names(DirectoryListing::Deep)?,
      ["secrets/api-key.txt", "sub/deeper/file", "top"]
    );
    assert_eq!(names(DirectoryListing::Flat)?, ["top"]);
    assert_eq!(
      names(DirectoryListing::List(paths(&["secrets/api-key.txt"])))?,
      ["secrets/api-key.txt"]
    );
    Ok(())
  }

  fn tree() -> anyhow::Result<Node> {
    Ok(serde_yaml::from_str(
      "top: a\nsub:\n  nested: b\n  deeper:\n    deepest: c\n",
    )?)
  }

  #[test]
  fn test_flat_and_deep_listings_name_what_the_walk_found() -> anyhow::Result<()>
  {
    let walked = paths(&["b", "a/c"]);
    assert_eq!(
      DirectoryListing::Deep.resolve(walked)?,
      [
        listed(Name::Path("a/c".into()), "a/c"),
        listed(Name::Path("b".into()), "b"),
      ]
    );
    assert_eq!(DirectoryListing::Deep.walks(), Some(Depth::Deep));
    assert_eq!(DirectoryListing::Flat.walks(), Some(Depth::Flat));
    Ok(())
  }

  #[test]
  fn test_lists_and_maps_name_their_files_themselves() -> anyhow::Result<()> {
    let list = DirectoryListing::List(paths(&["./a/b", "c"]));
    assert_eq!(list.walks(), None);
    assert_eq!(
      list.resolve(Vec::new())?,
      [
        listed(Name::Path("a/b".into()), "a/b"),
        listed(Name::Path("c".into()), "c"),
      ]
    );

    let map = DirectoryListing::Map(BTreeMap::from([(
      "KEY".to_string(),
      PathBuf::from("a/b"),
    )]));
    assert_eq!(
      map.resolve(Vec::new())?,
      [listed(Name::Given("KEY".into()), "a/b")]
    );
    Ok(())
  }

  #[test]
  fn test_listed_paths_stay_inside_the_root() {
    for path in ["../outside", "/etc/hostname"] {
      let list = DirectoryListing::List(paths(&[path]));
      assert!(
        matches!(list.resolve(Vec::new()), Err(CrylError::Validation(_))),
        "{path}"
      );
    }
  }

  #[test]
  fn test_names_are_joined_the_way_a_step_wants() -> anyhow::Result<()> {
    let path = Name::Path("db/user".into());
    assert_eq!(path.joined("_"), "db_user");
    assert_eq!(path.joined("-"), "db-user");
    assert_eq!(Name::Given("a/b".into()).joined("_"), "a/b");
    assert_eq!(Name::Given("a/b".into()).to_path()?, PathBuf::from("a/b"));
    assert!(Name::Given("../a".into()).to_path().is_err());
    Ok(())
  }

  #[test]
  fn test_a_tree_lists_like_a_directory() -> anyhow::Result<()> {
    let tree = tree()?;
    let names = |listing| -> anyhow::Result<Vec<String>> {
      Ok(
        tree
          .list(&listing, false)?
          .into_iter()
          .map(|(listed, _)| listed.name.joined("/"))
          .collect(),
      )
    };
    assert_eq!(names(DirectoryListing::Flat)?, ["top"]);
    assert_eq!(
      names(DirectoryListing::Deep)?,
      ["sub/deeper/deepest", "sub/nested", "top"]
    );
    assert_eq!(
      tree.list(&DirectoryListing::List(paths(&["sub/nested"])), false)?,
      [(
        listed(Name::Path("sub/nested".into()), "sub/nested"),
        b"b".to_vec()
      )]
    );
    Ok(())
  }

  #[test]
  fn test_a_tree_misses_files_like_a_directory() -> anyhow::Result<()> {
    let tree = tree()?;
    let missing = DirectoryListing::List(paths(&["ghost", "sub"]));
    assert!(matches!(
      tree.list(&missing, false),
      Err(CrylError::DirectoryListing(_))
    ));
    assert!(tree.list(&missing, true)?.is_empty());
    Ok(())
  }

  #[test]
  fn test_a_tree_is_built_from_paths_and_written_in_any_format()
  -> anyhow::Result<()> {
    let mut tree = Node::directory();
    tree.insert(Path::new("top"), "a".to_string())?;
    tree.insert(Path::new("sub/nested"), "b".to_string())?;
    tree.insert(Path::new("sub/deeper/deepest"), "c".to_string())?;
    assert_eq!(tree, self::tree()?);

    let json = serde_json::to_string(&tree)?;
    assert_eq!(serde_json::from_str::<Node>(&json)?, tree);
    let toml = toml::to_string(&tree)?;
    assert_eq!(toml::from_str::<Node>(&toml)?, tree);

    assert!(
      tree
        .insert(Path::new("top/below"), "x".to_string())
        .is_err()
    );
    assert!(tree.insert(Path::new("sub"), "x".to_string()).is_err());
    assert!(tree.insert(Path::new("../out"), "x".to_string()).is_err());
    Ok(())
  }
}
