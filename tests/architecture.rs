use std::fs;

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
  let justfile = fs::read_to_string("justfile").unwrap();
  let workflow = fs::read_to_string(".github/workflows/check.yaml").unwrap();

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

#[test]
fn declared_minimum_rust_versions_are_the_tested_toolchain() {
  let workflow = fs::read_to_string(".github/workflows/check.yaml").unwrap();
  let tested = pinned_value(&workflow, "RUST_TOOLCHAIN:");

  for manifest in ["Cargo.toml", "rossweisse/Cargo.toml"] {
    let source = fs::read_to_string(manifest).unwrap();
    let declared = pinned_value(&source, "rust-version =");

    assert!(
      tested == declared || tested.starts_with(&format!("{declared}.")),
      "{manifest} declares Rust {declared}, but CI tests {tested}",
    );
  }
}

#[test]
fn every_example_is_documented() {
  let readme = fs::read_to_string("examples/README.md").unwrap();

  for example in fs::read_dir("examples").unwrap() {
    let path = example.unwrap().path();

    if path.extension().is_none_or(|extension| extension != "rs") {
      continue;
    }

    let file_name = path.file_name().unwrap().to_string_lossy();

    assert!(
      readme.contains(&format!("](./{file_name})")),
      "examples/README.md has no section linking to {file_name}",
    );
  }
}
