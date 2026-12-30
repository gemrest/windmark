macro_rules! invalid_declaration {
  () => {
    #[rossweisse::router]
    struct Capsule { value: , }
  };
}

invalid_declaration!();

#[rossweisse::router(value)]
struct MissingInitializer {
  value: usize,
}

fn main() {}
