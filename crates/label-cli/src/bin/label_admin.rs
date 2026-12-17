use clap::{Parser, Subcommand};
use label_store::system::{SystemStore, generate_token};
use std::path::PathBuf;

#[derive(Parser, Debug)]
#[command(name = "label-admin", about = "LabelForge system user administration")]
struct Cli {
    #[arg(long, default_value = "data")]
    root: PathBuf,
    #[command(subcommand)]
    command: Command,
}

#[derive(Subcommand, Debug)]
enum Command {
    /// List system users.
    Users,
    /// Add a user; prints a generated token once.
    AddUser {
        name: String,
        #[arg(long, default_value = "operator")]
        role: String,
        #[arg(long)]
        token: Option<String>,
    },
    /// Disable a user by name.
    DisableUser { name: String },
}

fn main() -> Result<(), Box<dyn std::error::Error>> {
    let cli = Cli::parse();
    let system = SystemStore::open(cli.root.join("system.db"))?;
    match cli.command {
        Command::Users => {
            for user in system.list_users()? {
                println!(
                    "{}\t{}\t{}\t{}\t{}",
                    user.id,
                    user.name,
                    user.role,
                    if user.disabled { "disabled" } else { "active" },
                    user.last_used
                        .map_or_else(|| "-".to_string(), |value| value.to_string())
                );
            }
        }
        Command::AddUser { name, role, token } => {
            let token = token.unwrap_or_else(generate_token);
            let user = system.add_user(&name, &role, &token)?;
            println!(
                "user {}\t{}\t{}\t(store this token now: {})",
                user.id, user.name, user.role, token
            );
        }
        Command::DisableUser { name } => {
            system.disable_user(&name)?;
            println!("disabled {name}");
        }
    }
    Ok(())
}
