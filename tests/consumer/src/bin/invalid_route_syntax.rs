macro_rules! invalid_declaration {
  () => {
    #[rossweisse::route]
    fn route(value: ) {}
  };
}

invalid_declaration!();

#[rossweisse::route(42)]
fn invalid_argument() {}

fn main() {}
