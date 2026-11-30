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

  ["src", "rossweisse/src"]
    .into_iter()
    .flat_map(|directory| source_files(&root.join(directory)))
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

  for (file_name, source) in
    [("justfile", &justfile), ("check.yaml", &workflow)]
  {
    for marker in ["cargo +", "rust-toolchain@", "--toolchain "] {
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

/// Map each name that `parent` re-exports from a sibling module to that
/// sibling, so imports of `super::Name` count as imports of the sibling.
fn parent_reexports(
  parent: &str,
  siblings: &[String],
) -> Vec<(String, String)> {
  let mut reexports = Vec::new();

  for statement in parent.split(';') {
    let statement: String = statement
      .lines()
      .map(str::trim)
      .filter(|line| !line.starts_with("//") && !line.starts_with('#'))
      .collect();
    let Some(path) = ["pub(crate) use ", "pub(super) use ", "pub use ", "use "]
      .iter()
      .find_map(|prefix| statement.strip_prefix(prefix))
    else {
      continue;
    };
    let Some((module, names)) = path.split_once("::") else {
      continue;
    };

    if siblings.iter().any(|sibling| sibling == module) {
      for name in names.trim_matches(['{', '}']).split(',') {
        if !name.trim().is_empty() {
          reexports.push((name.trim().to_owned(), module.to_owned()));
        }
      }
    }
  }

  reexports
}

/// Return the sibling modules that `source` imports through `super::`.
fn sibling_imports(
  source: &str,
  siblings: &[String],
  reexports: &[(String, String)],
) -> Vec<String> {
  let mut imports = Vec::new();

  for (start, _) in source.match_indices("use super::") {
    let declaration =
      &source[start..start + source[start..].find(';').unwrap()];

    for sibling in siblings {
      let qualified = format!("{sibling}::");
      let imported = declaration.split(|character: char| {
        !(character.is_alphanumeric() || character == '_' || character == ':')
      });

      if imported
        .map(|path| path.trim_start_matches("super::"))
        .any(|path| {
          path.starts_with(&qualified)
            || path == sibling
            || reexports
              .iter()
              .any(|(name, module)| module == sibling && path == name)
        })
        && !imports.contains(sibling)
      {
        imports.push(sibling.clone());
      }
    }
  }

  for sibling in siblings {
    let referenced = [
      format!("super::{sibling}::"),
      format!("crate::router::{sibling}::"),
    ]
    .iter()
    .any(|path| source.contains(path.as_str()));

    if referenced && !imports.contains(sibling) {
      imports.push(sibling.clone());
    }
  }

  imports
}

#[test]
fn router_submodules_form_no_cycles() {
  let directory = Path::new(env!("CARGO_MANIFEST_DIR")).join("src/router");
  let modules: Vec<(String, String)> = fs::read_dir(&directory)
    .unwrap()
    .map(|entry| entry.unwrap().path())
    .filter(|path| path.extension().is_some_and(|extension| extension == "rs"))
    .map(|path| {
      (
        path.file_stem().unwrap().to_string_lossy().into_owned(),
        fs::read_to_string(&path).unwrap(),
      )
    })
    .filter(|(name, _)| name != "tests")
    .collect();
  let names: Vec<String> =
    modules.iter().map(|(name, _)| name.clone()).collect();
  let parent = fs::read_to_string(directory.with_extension("rs")).unwrap();
  let reexports = parent_reexports(&parent, &names);
  let edges: Vec<(String, Vec<String>)> = modules
    .iter()
    .map(|(name, source)| {
      (name.clone(), sibling_imports(source, &names, &reexports))
    })
    .collect();
  let imports_of = |name: &str| {
    edges
      .iter()
      .find(|(module, _)| module == name)
      .map_or(&[][..], |(_, imports)| imports.as_slice())
  };

  for (start, _) in &edges {
    let mut path = vec![start.clone()];
    let mut pending = vec![(start.clone(), 0)];

    while let Some((module, depth)) = pending.pop() {
      path.truncate(depth);
      path.push(module.clone());

      for import in imports_of(&module) {
        assert!(
          import != start,
          "router submodules import each other in a cycle: {} -> {start}",
          path.join(" -> "),
        );

        if !path.contains(import) {
          pending.push((import.clone(), depth + 1));
        }
      }
    }
  }

  assert!(
    imports_of("request_handler").contains(&"routes".to_owned())
      && imports_of("response_encoding").contains(&"request".to_owned())
      && reexports.iter().any(|(name, _)| name == "ConnectionLimits"),
    "the import scan no longer recognises sibling imports",
  );
}

#[test]
fn blocking_locks_recover_from_poisoning() {
  for (path, source) in library_sources() {
    if is_unit_test_module(&path) {
      continue;
    }

    for acquisition in [".lock()", ".read()", ".write()"] {
      for (position, _) in source.match_indices(acquisition) {
        let continuation = source[position + acquisition.len()..].trim_start();

        assert!(
          continuation.starts_with(".await")
            || continuation
              .starts_with(".unwrap_or_else(PoisonError::into_inner)"),
          "{path} acquires a lock without the crate's poisoning policy: \
           recover with `PoisonError::into_inner`",
        );
      }
    }
  }
}

#[test]
fn discarded_results_state_why() {
  for (path, source) in library_sources() {
    let lines: Vec<&str> = source.lines().collect();

    for (index, line) in lines.iter().enumerate() {
      if line.trim_start().starts_with("let _ =") {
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

#[test]
fn log_messages_never_include_request_data() {
  for (path, source) in library_sources() {
    if is_unit_test_module(&path) {
      continue;
    }

    for level in ["error!(", "warn!(", "info!(", "debug!(", "trace!("] {
      for (position, _) in source.match_indices(level) {
        let line_start =
          source[..position].rfind('\n').map_or(0, |start| start + 1);

        if source[line_start..position].trim_start().starts_with("//") {
          continue;
        }

        let arguments = &source[position + level.len()..];
        let invocation =
          &arguments[..arguments.find(");").unwrap_or(arguments.len())];

        for identifier in logged_identifiers(invocation) {
          assert!(
            ![
              "url",
              "peer_address",
              "certificate",
              "context",
              "route_context",
              "hook_context",
              "error_context",
              "parameters",
              "request",
            ]
            .contains(&identifier.as_str()),
            "{path} logs `{identifier}`; ADR-008 keeps request data out of \
             library logs",
          );
        }
      }
    }
  }
}

/// Return the identifiers a log invocation's arguments mention: names outside
/// string literals and names captured by `{name}` placeholders, but not the
/// words of the message itself.
fn logged_identifiers(arguments: &str) -> Vec<String> {
  let mut identifiers = Vec::new();
  let mut current = String::new();
  let mut in_string = false;
  let mut in_placeholder = false;
  let mut characters = arguments.chars().peekable();

  while let Some(character) = characters.next() {
    let collecting = !in_string || in_placeholder;

    if collecting && (character.is_alphanumeric() || character == '_') {
      current.push(character);

      continue;
    }

    if !current.is_empty() {
      identifiers.push(std::mem::take(&mut current));
    }

    match character {
      '\\' if in_string => {
        characters.next();
      }
      '"' => {
        in_string = !in_string;
        in_placeholder = false;
      }
      '{' if in_string =>
        if characters.peek() == Some(&'{') {
          characters.next();
        } else {
          in_placeholder = true;
        },
      ':' | '}' if in_placeholder => in_placeholder = false,
      _ => {}
    }
  }

  if !current.is_empty() {
    identifiers.push(current);
  }

  identifiers
}

#[test]
fn the_route_matcher_stays_an_implementation_detail() {
  for (path, source) in library_sources() {
    if ["src/router/routes.rs", "src/context/parameters.rs"]
      .contains(&path.as_str())
      || is_unit_test_module(&path)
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

#[test]
fn no_module_is_a_catch_all() {
  for (path, _) in library_sources() {
    let module = Path::new(&path).file_stem().unwrap().to_string_lossy();

    assert!(
      !["utilities", "utils", "helpers", "common", "misc"]
        .contains(&module.as_ref()),
      "{path} is a catch-all module; name modules for their responsibility",
    );
  }
}

#[test]
fn declared_minimum_rust_versions_are_the_tested_toolchain() {
  let root = Path::new(env!("CARGO_MANIFEST_DIR"));
  let workflow =
    fs::read_to_string(root.join(".github/workflows/check.yaml")).unwrap();
  let tested = pinned_value(&workflow, "RUST_TOOLCHAIN:");

  for manifest in ["Cargo.toml", "rossweisse/Cargo.toml"] {
    let source = fs::read_to_string(root.join(manifest)).unwrap();
    let declared = pinned_value(&source, "rust-version =");

    assert!(
      tested == declared || tested.starts_with(&format!("{declared}.")),
      "{manifest} declares Rust {declared}, but CI tests {tested}",
    );
  }
}
