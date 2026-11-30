//! These tests turn the crate's structural conventions into failing checks.
//! `docs/architecture/decisions.md` records why each convention exists.

use std::{
  fs,
  path::{Path, PathBuf},
};

fn source_files(directory: &Path) -> Vec<PathBuf> {
  let mut files = Vec::new();

  for entry in fs::read_dir(directory).unwrap() {
    let path = entry.unwrap().path();

    if path.is_dir() {
      files.extend(source_files(&path));
    } else if path.extension().is_some_and(|extension| extension == "rs") {
      files.push(path);
    }
  }

  files.sort();

  files
}

fn library_sources() -> Vec<(String, String)> {
  let root = Path::new(env!("CARGO_MANIFEST_DIR"));

  source_files(&root.join("src"))
    .into_iter()
    .map(|path| {
      let relative = path
        .strip_prefix(root)
        .unwrap()
        .to_string_lossy()
        .replace('\\', "/");

      (relative, fs::read_to_string(path).unwrap())
    })
    .collect()
}

fn is_unit_test_module(path: &str) -> bool { path.ends_with("/tests.rs") }

#[test]
fn only_the_runtime_module_selects_an_async_runtime() {
  for (path, source) in library_sources() {
    if ["src/lib.rs", "src/runtime.rs"].contains(&path.as_str())
      || is_unit_test_module(&path)
    {
      continue;
    }

    for runtime in ["tokio", "async_std", "async-std"] {
      assert!(
        !source.contains(&format!("feature = \"{runtime}\""))
          && !source.contains(&format!("{runtime}::"))
          && !source.contains(&format!("{runtime}_openssl")),
        "{path} names the {runtime} runtime; use `crate::runtime` instead",
      );
    }
  }
}

#[test]
fn dependencies_are_imported_explicitly() {
  for (path, source) in library_sources() {
    assert!(
      !source.contains("#[macro_use]") && !source.contains("extern crate"),
      "{path} imports macros implicitly; name them in a `use` declaration",
    );
  }
}

#[test]
fn every_example_is_documented() {
  let examples = Path::new(env!("CARGO_MANIFEST_DIR")).join("examples");
  let readme = fs::read_to_string(examples.join("README.md")).unwrap();

  for example in source_files(&examples) {
    let file_name = example.file_name().unwrap().to_string_lossy();

    assert!(
      readme.contains(&format!("](./{file_name})")),
      "examples/README.md has no section linking to {file_name}",
    );
  }
}

fn pinned_value<'source>(source: &'source str, prefix: &str) -> &'source str {
  source
    .lines()
    .find_map(|line| line.trim().strip_prefix(prefix))
    .unwrap_or_else(|| panic!("no line starts with `{prefix}`"))
    .trim()
    .trim_matches('"')
}

#[test]
fn local_and_continuous_integration_toolchains_agree() {
  let root = Path::new(env!("CARGO_MANIFEST_DIR"));
  let justfile = fs::read_to_string(root.join("justfile")).unwrap();
  let workflow =
    fs::read_to_string(root.join(".github/workflows/check.yaml")).unwrap();

  for (recipe_variable, workflow_variable) in [
    ("rustfmt-toolchain :=", "RUSTFMT_TOOLCHAIN:"),
    ("rust-toolchain :=", "RUST_TOOLCHAIN:"),
  ] {
    assert_eq!(
      pinned_value(&justfile, recipe_variable),
      pinned_value(&workflow, workflow_variable),
      "the justfile and CI pin different toolchains",
    );
  }
}
