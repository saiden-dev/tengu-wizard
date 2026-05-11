//! Clap definitions and small CLI helpers.

use clap::{Parser, Subcommand};
use console::style;

use crate::archetype::registry;

#[derive(Parser, Debug)]
#[command(
    name = "tengu-wizard",
    version,
    about = "AI-driven app bootstrap wizard for Tengu archetypes"
)]
pub struct Cli {
    #[command(subcommand)]
    pub command: Command,
}

#[derive(Subcommand, Debug)]
pub enum Command {
    /// Interactive wizard to scaffold a new app. Any flag set switches to
    /// non-interactive mode for that prompt (remaining prompts still ask).
    /// Pass `--yes` to skip the final confirmation as well.
    New {
        /// Project name (kebab-case).
        name: Option<String>,
        /// Archetype slug (e.g. `rails-8`). Default: only available one.
        #[arg(long)]
        archetype: Option<String>,
        /// Primary palette colour (blue / green / red / orange).
        #[arg(long)]
        primary_color: Option<String>,
        /// Tengu host string (default: `tengu@tengu.host:`).
        #[arg(long)]
        tengu_host: Option<String>,
        /// GitHub owner (user or org); default `aladac`.
        #[arg(long)]
        gh_owner: Option<String>,
        /// Make the GitHub repo private (default: public).
        #[arg(long)]
        gh_private: bool,
        /// Skip all GitHub operations (local-only run).
        #[arg(long)]
        no_gh: bool,
        /// Skip the final "Proceed?" confirmation prompt.
        #[arg(long, short = 'y')]
        yes: bool,
        /// Enable Loremaster AI-assist (claude --print --json-schema). Default: ask interactively.
        #[arg(long)]
        ai: bool,
        /// Skip Loremaster AI-assist even if claude is available.
        #[arg(long)]
        no_ai: bool,
    },
    /// List available archetypes.
    Archetypes,
    /// Verify prerequisites (gh, rails, tengu, ...).
    Check,
}

/// Print the list of registered archetypes.
pub fn list_archetypes() {
    println!("{}", style("Available archetypes:").bold());
    for arch in registry() {
        println!(
            "  {}  {}",
            style(arch.name()).cyan().bold(),
            style(arch.description()).dim()
        );
    }
}

/// Validate that a project name is kebab-case (a-z, 0-9, hyphen separators).
pub fn validate_name(name: &str) -> Result<(), String> {
    if name.is_empty() {
        return Err("name cannot be empty".into());
    }
    if !name
        .chars()
        .all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || c == '-')
    {
        return Err("name must be kebab-case: lowercase letters, digits, hyphens".into());
    }
    if name.starts_with('-') || name.ends_with('-') {
        return Err("name cannot start or end with '-'".into());
    }
    if name.contains("--") {
        return Err("name cannot contain consecutive hyphens".into());
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::validate_name;

    #[test]
    fn accepts_kebab() {
        assert!(validate_name("my-app").is_ok());
        assert!(validate_name("app42").is_ok());
        assert!(validate_name("a").is_ok());
    }

    #[test]
    fn rejects_bad_names() {
        assert!(validate_name("").is_err());
        assert!(validate_name("MyApp").is_err());
        assert!(validate_name("-bad").is_err());
        assert!(validate_name("bad-").is_err());
        assert!(validate_name("foo--bar").is_err());
        assert!(validate_name("foo_bar").is_err());
    }
}
