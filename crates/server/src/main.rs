use std::{env, net::SocketAddr, process::ExitCode};

use tokio::net::TcpListener;

#[tokio::main]
async fn main() -> ExitCode {
    let bind = match parse_args() {
        Ok(Some(bind)) => bind,
        Ok(None) => return ExitCode::SUCCESS,
        Err(error) => {
            eprintln!("error: {error}\n\n{}", usage());
            return ExitCode::from(2);
        }
    };
    let listener = match TcpListener::bind(bind).await {
        Ok(listener) => listener,
        Err(error) => {
            eprintln!("cannot bind {bind}: {error}");
            return ExitCode::FAILURE;
        }
    };
    println!("Miners server listening on {bind}");
    println!("Room state is in memory; press Ctrl+C to stop.");
    if let Err(error) = miners_server::run(listener).await {
        eprintln!("server stopped: {error}");
        return ExitCode::FAILURE;
    }
    ExitCode::SUCCESS
}

fn parse_args() -> Result<Option<SocketAddr>, String> {
    let mut args = env::args().skip(1);
    let mut bind = "127.0.0.1:7000".parse().expect("valid default address");
    while let Some(arg) = args.next() {
        match arg.as_str() {
            "--bind" | "-b" => {
                let value = args.next().ok_or("--bind requires an IP:PORT value")?;
                bind = value
                    .parse()
                    .map_err(|_| format!("invalid socket address: {value}"))?;
            }
            "--help" | "-h" => {
                println!("{}", usage());
                return Ok(None);
            }
            _ => return Err(format!("unknown argument: {arg}")),
        }
    }
    Ok(Some(bind))
}

fn usage() -> &'static str {
    "miners-server 0.1.0\n\nUSAGE:\n    miners-server [--bind IP:PORT]\n\nOPTIONS:\n    -b, --bind IP:PORT    Listen address (default: 127.0.0.1:7000)\n    -h, --help            Print help"
}

#[cfg(test)]
mod tests {
    use super::usage;

    #[test]
    fn help_mentions_default_bind() {
        assert!(usage().contains("127.0.0.1:7000"));
    }
}
