//! These tests turn the crate's structural conventions into failing checks.
//! `docs/architecture/decisions.md` records why each convention exists. They
//! read repository files, so the published package excludes them.

use std::{
  fs,
  path::{Path, PathBuf},
};

fn repository_root() -> &'static Path { Path::new(env!("CARGO_MANIFEST_DIR")) }

fn read_repository_file(relative_path: &str) -> String {
  fs::read_to_string(repository_root().join(relative_path)).unwrap()
}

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

/// Return each library source file of Windmark and Rossweisse with its path
/// relative to the repository root.
fn library_sources() -> Vec<(String, String)> {
  ["src", "rossweisse/src"]
    .into_iter()
    .flat_map(|directory| source_files(&repository_root().join(directory)))
    .map(|path| {
      let relative = path
        .strip_prefix(repository_root())
        .unwrap()
        .to_string_lossy()
        .replace('\\', "/");

      (relative, fs::read_to_string(path).unwrap())
    })
    .collect()
}

fn non_test_library_sources() -> Vec<(String, String)> {
  library_sources()
    .into_iter()
    .filter(|(path, _)| !path.ends_with("/tests.rs"))
    .collect()
}

fn pinned_value<'source>(source: &'source str, prefix: &str) -> &'source str {
  source
    .lines()
    .find_map(|line| line.trim().strip_prefix(prefix))
    .unwrap_or_else(|| panic!("no line starts with `{prefix}`"))
    .trim()
    .trim_matches('"')
}

/// ADR-001.
#[test]
fn only_the_runtime_module_selects_an_async_runtime() {
  for (path, source) in non_test_library_sources() {
    if ["src/lib.rs", "src/runtime.rs"].contains(&path.as_str()) {
      continue;
    }

    let compact_source: String = source
      .chars()
      .filter(|character| !character.is_whitespace())
      .collect();

    for runtime in ["tokio", "async_std", "async-std"] {
      assert!(
        !compact_source.contains(&format!("feature=\"{runtime}\""))
          && !compact_source.contains(&format!("{runtime}::"))
          && !compact_source.contains(&format!("{runtime}_openssl")),
        "{path} names the {runtime} runtime; use `crate::runtime` instead",
      );
    }
  }
}

/// ADR-006.
#[test]
fn dependencies_are_imported_explicitly() {
  for (path, source) in library_sources() {
    assert!(
      !source.contains("#[macro_use]") && !source.contains("extern crate"),
      "{path} imports macros implicitly; name them in a `use` declaration",
    );
  }
}

/// ADR-009.
#[test]
fn local_and_continuous_integration_toolchains_agree() {
  let justfile = read_repository_file("justfile");
  let workflow = read_repository_file(".github/workflows/check.yaml");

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

  for (file_name, source) in
    [("justfile", &justfile), ("check.yaml", &workflow)]
  {
    for marker in ["cargo +", "rust-toolchain@", "--toolchain ", "toolchain: "]
    {
      for (position, _) in source.match_indices(marker) {
        let pinned = &source[position + marker.len()..];

        assert!(
          !pinned.starts_with(|character: char| character.is_ascii_digit())
            && !pinned.starts_with("nightly")
            && !pinned.starts_with("stable"),
          "{file_name} spells a toolchain after `{marker}` instead of using \
           its declared pin",
        );
      }
    }
  }
}

/// ADR-011.
#[test]
fn blocking_locks_recover_from_poisoning() {
  for (path, source) in non_test_library_sources() {
    for acquisition in [".lock()", ".read()", ".write()"] {
      for (position, _) in source.match_indices(acquisition) {
        let recovery: String = source[position + acquisition.len()..]
          .chars()
          .filter(|character| !character.is_whitespace())
          .take(64)
          .collect();

        assert!(
          recovery.starts_with(".await")
            || recovery.starts_with(".unwrap_or_else(PoisonError::into_inner)")
            || recovery.starts_with(
              ".unwrap_or_else(std::sync::PoisonError::into_inner)"
            ),
          "{path} acquires a lock without the crate's poisoning policy: \
           recover with `PoisonError::into_inner`",
        );
      }
    }
  }
}

/// ADR-012.
#[test]
fn discarded_results_state_why() {
  for (path, source) in non_test_library_sources() {
    let lines: Vec<&str> = source.lines().collect();

    for (index, line) in lines.iter().enumerate() {
      let statement = line.trim_start();

      let discards = statement.starts_with("let _ =")
        || (statement.starts_with("_ =") && !statement.starts_with("_ =>"));

      if discards {
        let previous =
          index.checked_sub(1).map_or("", |previous| lines[previous]);

        assert!(
          previous.trim_start().starts_with("//"),
          "{path}:{} discards a result without a comment saying why",
          index + 1,
        );
      }
    }
  }
}

/// ADR-013.
#[test]
fn the_route_matcher_stays_an_implementation_detail() {
  for (path, source) in non_test_library_sources() {
    if ["src/router/routes.rs", "src/context/parameters.rs"]
      .contains(&path.as_str())
    {
      continue;
    }

    assert!(
      !source.contains("matchit"),
      "{path} names `matchit`; keep it inside `router::routes` so upgrades do \
       not change the public API",
    );
  }
}

/// ADR-014.
#[test]
fn no_module_is_a_catch_all() {
  let catch_all_names = ["utilities", "utils", "helpers", "common", "misc"];

  for (path, source) in library_sources() {
    let module_path = path.trim_end_matches(".rs");

    for name in catch_all_names {
      assert!(
        !module_path.split('/').any(|component| component == name)
          && !source.contains(&format!("mod {name} ")),
        "{path} declares a catch-all `{name}` module; name modules for their \
         responsibility",
      );
    }
  }
}

/// ADR-015.
#[test]
fn declared_minimum_rust_versions_are_the_tested_toolchain() {
  let workflow = read_repository_file(".github/workflows/check.yaml");
  let tested = pinned_value(&workflow, "RUST_TOOLCHAIN:");

  for manifest in ["Cargo.toml", "rossweisse/Cargo.toml"] {
    let source = read_repository_file(manifest);
    let declared = pinned_value(&source, "rust-version =");

    assert!(
      tested == declared || tested.starts_with(&format!("{declared}.")),
      "{manifest} declares Rust {declared}, but CI tests {tested}",
    );
  }
}

#[test]
fn every_example_is_documented() {
  let readme = read_repository_file("examples/README.md");

  for example in source_files(&repository_root().join("examples")) {
    let file_name = example.file_name().unwrap().to_string_lossy();

    assert!(
      readme.contains(&format!("](./{file_name})")),
      "examples/README.md has no section linking to {file_name}",
    );
  }
}
