//! tengu-wizard: AI-driven app bootstrap wizard.
//!
//! Entry point — wires clap to the wizard, archetype registry, and prerequisite
//! checks. All business logic lives in the library crate.

use anyhow::Result;
use clap::Parser;
use tengu_wizard::cli::{self, Cli, Command};
use tengu_wizard::{prereq, wizard};

#[tokio::main]
async fn main() -> Result<()> {
    let cli = Cli::parse();

    match cli.command {
        Command::New {
            name,
            archetype,
            primary_color,
            tengu_host,
            gh_owner,
            gh_private,
            no_gh,
            yes,
            ai,
            no_ai,
        } => {
            wizard::run_new(wizard::NewOpts {
                name,
                archetype,
                primary_color,
                tengu_host,
                gh_owner,
                gh_private,
                no_gh,
                yes,
                ai,
                no_ai,
            })
            .await
        }
        Command::Archetypes => {
            cli::list_archetypes();
            Ok(())
        }
        Command::Check => prereq::run_check().await,
    }
}
