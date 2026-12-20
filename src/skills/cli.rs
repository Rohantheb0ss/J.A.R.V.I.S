use super::{
    Metadata, PathBuf, Result, invalid,
    store::{self, Package, Store},
};
use crate::config::SkillsConfig;
use clap::Subcommand;

#[derive(Subcommand)]
pub(crate) enum Command {
    /// List installed skills and their status
    List,
    /// View an installed skill or one of its text resources
    Show {
        name: String,
        #[arg(long)]
        resource: Option<String>,
    },
    /// Validate, review and install a local skill directory
    Install { directory: PathBuf },
    /// Create a skill template in a new external directory
    Create {
        name: String,
        directory: PathBuf,
        #[arg(long)]
        description: String,
    },
    /// Enable an installed skill for discovery
    Enable { name: String },
    /// Hide an installed skill from discovery
    Disable { name: String },
    /// Remove an installed skill by name
    Remove { name: String },
    /// Validate a local skill directory before installation
    Validate { directory: PathBuf },
}

pub(crate) async fn run(command: Command, config: &SkillsConfig) -> Result<()> {
    match command {
        Command::Create {
            name,
            directory,
            description,
        } => {
            store::create(
                &directory,
                &Metadata {
                    name,
                    description,
                    version: "1.0.0".into(),
                },
            )?;
            println!("Skill template created. Edit SKILL.md, then validate and install it.");
        }
        Command::Validate { directory } => {
            let package = Package::read(&directory, false)?;
            describe(&package);
            println!("Skill package is valid.");
        }
        Command::Install { directory } => {
            let package = Package::read(&directory, false)?;
            let store = Store::new(config)?;
            describe(&package);
            println!(
                "\n{}\nInstalled skills start disabled. When enabled, their descriptions and selected text may be sent to native ChatGPT.",
                package.body
            );
            if crate::automation::confirm_local(format!(
                "install skill {} {}",
                package.data.name, package.data.version
            ))
            .await?
            {
                store.install(&package)?;
                println!(
                    "Installed {} (disabled). Use skills enable {}.",
                    package.data.name, package.data.name
                );
            } else {
                println!("Installation declined.");
            }
        }
        Command::List => {
            let entries = Store::new(config)?.list()?;
            if entries.is_empty() {
                println!("No installed skills.");
            }
            if !config.enabled {
                println!("Skill discovery is disabled for this configuration.");
            }
            for entry in entries.values() {
                let status = if entry.enabled { "enabled" } else { "disabled" };
                println!(
                    "{} | {} | {status} | {}",
                    entry.data.name, entry.data.version, entry.data.description
                );
            }
        }
        Command::Show { name, resource } => {
            let package = Store::new(config)?.package(&name)?;
            if let Some(resource) = resource {
                if super::resource_path(&resource).is_none() {
                    return Err(invalid(
                        "Use an exact references/ or templates/ resource path.",
                    ));
                }
                println!(
                    "{}",
                    package
                        .resource(&resource)
                        .ok_or_else(|| invalid("The requested skill resource is absent."))?
                );
            } else {
                describe(&package);
                println!("\n{}", package.body);
            }
        }
        Command::Enable { name } => {
            Store::new(config)?.enable(&name, true)?;
            println!("Enabled {name}.");
        }
        Command::Disable { name } => {
            Store::new(config)?.enable(&name, false)?;
            println!("Disabled {name}.");
        }
        Command::Remove { name } => {
            Store::new(config)?.remove(&name)?;
            println!("Removed {name}.");
        }
    }
    Ok(())
}

fn describe(package: &Package) {
    println!(
        "{} | {} | {}",
        package.data.name, package.data.version, package.data.description
    );
    for path in package.paths() {
        println!("  {path}");
    }
}
