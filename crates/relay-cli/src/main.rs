use clap::{Parser, Subcommand};

#[derive(Parser)]
#[command(name = "relay", version, about = "Relay mail CLI")]
struct Cli {
    #[arg(long, global = true)]
    json: bool,
    #[command(subcommand)]
    cmd: Cmd,
}

#[derive(Subcommand)]
enum Cmd {
    /// Store an API token created in Settings → Developer
    Login,
    /// List threads in a folder
    Ls { folder: Option<String> },
}

fn main() -> anyhow::Result<()> {
    let cli = Cli::parse();
    match cli.cmd {
        Cmd::Login | Cmd::Ls { .. } => {
            eprintln!("not implemented yet (phase 4)");
            std::process::exit(1);
        }
    }
}
