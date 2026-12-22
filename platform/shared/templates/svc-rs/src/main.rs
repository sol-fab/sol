use sol_obs::Obs;
use sol_svc::axum::{routing::get, Extension, Router};
use sol_svc::{Principal, Service};

async fn root() -> &'static str {
    "ok"
}

async fn identity(Extension(principal): Extension<Principal>) -> String {
    match principal {
        Principal::Public => "public".to_string(),
        Principal::Unit { unit, .. } => unit,
    }
}

#[tokio::main]
async fn main() {
    let obs = Obs::from_env("{{binary}}");
    let routes = Router::new()
        .route("/", get(root))
        .route("/identity", get(identity));
    // `/` is an explicit external exception to Sol's workload-identity
    // boundary. `/identity` keeps the default and requires a declared caller.
    if let Err(error) = Service::new(obs).routes(routes).external("/").run().await {
        eprintln!("{{binary}}: {error}");
        std::process::exit(1);
    }
}
