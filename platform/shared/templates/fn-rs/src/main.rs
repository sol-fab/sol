use sol_fn::{Function, FunctionError};
use sol_obs::Obs;

async fn run() -> Result<(), String> {
    println!("[{{binary}}] running");
    Ok(())
}

#[tokio::main]
async fn main() {
    let obs = Obs::from_env("{{binary}}");
    match Function::new(obs).run(run()).await {
        Ok(()) => {}
        Err(FunctionError::Signalled) => std::process::exit(130),
        Err(error) => {
            eprintln!("{{binary}}: {error}");
            std::process::exit(1);
        }
    }
}
