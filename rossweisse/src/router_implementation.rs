use proc_macro::TokenStream;
use quote::quote;
use syn::{ext::IdentExt, parse::Parser, Ident, Token};

syn::custom_keyword!(route);

fn route_alias(
  input: syn::parse::ParseStream<'_>,
) -> syn::Result<Option<Ident>> {
  if input.is_empty() {
    return Ok(None);
  }

  input.parse::<route>()?;
  input.parse::<Token![=]>()?;

  input.parse().map(Some)
}

pub fn expand(
  arguments: TokenStream,
  item: &syn::ItemImpl,
) -> syn::Result<TokenStream> {
  let alias = route_alias.parse(arguments)?;
  let mut mounts = Vec::new();

  for member in &item.items {
    let syn::ImplItem::Fn(method) = member else {
      continue;
    };
    let name = &method.sig.ident;

    if ["new", "_new", "run", "router"]
      .iter()
      .any(|reserved| name == reserved)
    {
      return Err(syn::Error::new_spanned(
        name,
        "this method name is reserved by Rossweisse",
      ));
    }

    let Some(route_attribute) = method.attrs.iter().find(|attribute| {
      let path = attribute.path();

      path
        .segments
        .last()
        .is_some_and(|segment| segment.ident.unraw() == "route")
        || path
          .get_ident()
          .zip(alias.as_ref())
          .is_some_and(|(name, alias)| name.unraw() == alias.unraw())
    }) else {
      continue;
    };
    // Each `#[route]` expansion reports its own malformed arguments, so an
    // argument that does not parse here only means the route is not `/`.
    let is_index = route_attribute
      .parse_args_with(crate::route_argument_selects_index)
      .unwrap_or(false);
    let path = if is_index {
      "/".to_owned()
    } else {
      format!("/{}", name.unraw())
    };
    let conditions = crate::conditional_attributes(&method.attrs);

    mounts.push(quote! {
      #(#conditions)*
      router.router.mount(#path, |context| Self::#name(context));
    });
  }

  let (implementation_generics, _, where_clause) =
    item.generics.split_for_impl();
  let name = &item.self_ty;
  let conditions = crate::conditional_attributes(&item.attrs);

  Ok(
    quote! {
      #item

      #(#conditions)*
      impl #implementation_generics #name #where_clause {
        pub fn new() -> Self {
          let mut router = Self::_new();

          #(#mounts)*

          router
        }
      }
    }
    .into(),
  )
}
