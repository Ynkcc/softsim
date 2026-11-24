use std::path::PathBuf;

use clap::{Parser, Subcommand};
use softsim_esim::{ActivationCode, EsimError, ber, saip};

#[derive(Debug, Parser)]
#[command(
    name = "esim-cli",
    about = "Inspect SGP.22 activation codes and TS.48 test profiles"
)]
struct Cli {
    #[command(subcommand)]
    command: Command,
}

#[derive(Debug, Subcommand)]
enum Command {
    /// Parse an `LPA:1$host$token` activation code.
    Activation { code: String },
    /// Dump the BER-TLV tree of a DER profile package.
    Tree {
        der: PathBuf,
        #[arg(long, default_value_t = 8)]
        depth: usize,
    },
    /// Print the parsed SAIP profile.
    Inspect { der: PathBuf },
    /// Export a normalised manifest (JSON) for softsim-core.
    Manifest {
        der: PathBuf,
        #[arg(short, long)]
        output: Option<PathBuf>,
    },
}

fn print_tree(nodes: &[ber::Tlv<'_>], depth: usize, limit: usize, prefix: &mut String) {
    for node in nodes {
        let value = if node.constructed() {
            String::new()
        } else {
            let printed = hex::encode(node.value);
            if printed.len() > 64 {
                format!(" = {}...", &printed[..64])
            } else {
                format!(" = {printed}")
            }
        };
        let name = saip::element_name(node.tag);
        let label = if name == "unknown" {
            String::new()
        } else {
            format!("  <{name}>")
        };
        println!(
            "{prefix}{:04x} len={}{}{}",
            node.tag,
            node.value.len(),
            value,
            label
        );
        if node.constructed() && depth < limit {
            prefix.push_str("  ");
            print_tree(&node.children, depth + 1, limit, prefix);
            prefix.truncate(prefix.len() - 2);
        }
    }
}

fn run(cli: Cli) -> Result<(), EsimError> {
    match cli.command {
        Command::Activation { code } => {
            let parsed = ActivationCode::parse(&code)?;
            println!("{}", serde_json::to_string_pretty(&parsed).unwrap());
        }
        Command::Tree { der, depth } => {
            let bytes = std::fs::read(&der)?;
            let nodes = ber::parse_all(&bytes)?;
            print_tree(&nodes, 0, depth, &mut String::new());
        }
        Command::Inspect { der } => {
            let bytes = std::fs::read(&der)?;
            let profile = saip::parse_profile(&bytes)?;
            println!("{}", serde_json::to_string_pretty(&profile).unwrap());
        }
        Command::Manifest { der, output } => {
            let manifest = softsim_esim::load_manifest(&der)?;
            match output {
                Some(path) => {
                    manifest.write_json(&path)?;
                    eprintln!("wrote {}", path.display());
                }
                None => println!("{}", manifest.to_json()?),
            }
        }
    }
    Ok(())
}

fn main() {
    let cli = Cli::parse();
    if let Err(error) = run(cli) {
        eprintln!("error: {error}");
        std::process::exit(1);
    }
}
