use windmark::{context::RouteContext, response::Response};

fn main() {
  let route = |context: RouteContext| {
    async move { Response::success(std::future::ready(context.url.path()).await) }
  };

  windmark::router::Router::new().mount("/", route);
}
