use proc_macro::TokenStream;
use quote::quote;

pub fn expand(item: &syn::ItemImpl) -> syn::Result<TokenStream> {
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
      attribute
        .path()
        .segments
        .last()
        .is_some_and(|segment| segment.ident == "route")
    }) else {
      continue;
    };
    let is_index = match &route_attribute.meta {
      syn::Meta::Path(_) => false,
      // Each `#[route]` expansion reports its own malformed arguments, so an
      // argument that does not parse here only means the route is not `/`.
      _ =>
        route_attribute
          .parse_args_with(crate::route_argument_selects_index)
          .unwrap_or(false),
    };
    let path = if is_index {
      "/".to_owned()
    } else {
      format!("/{name}")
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
