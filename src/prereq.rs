//! Prerequisite checking — verifies external binaries exist on PATH.

use anyhow::Result;
use console::style;

use crate::archetype::registry;

/// Run `check` subcommand: report archetypes + missing binaries.
pub async fn run_check() -> Result<()> {
    println!("{}", style("Tengu prerequisite check").bold());
    let mut all_ok = true;

    // Global tools always required.
    for bin in &["git", "gh", "op"] {
        all_ok &= report(bin);
    }

    // Per-archetype prerequisites.
    for arch in registry() {
        println!("\n{} {}", style(arch.name()).cyan().bold(), style("requires:").dim());
        for bin in arch.prerequisites() {
            all_ok &= report(bin);
        }
    }

    if all_ok {
        println!("\n{}", style("All prerequisites satisfied.").green().bold());
    } else {
        println!(
            "\n{}",
            style("Some prerequisites are missing — see above.").red().bold()
        );
    }
    Ok(())
}

fn report(bin: &str) -> bool {
    match which::which(bin) {
        Ok(path) => {
            println!("  {} {}  {}", style("[ok]").green(), bin, style(path.display()).dim());
            true
        }
        Err(_) => {
            println!("  {} {}", style("[--]").red(), bin);
            false
        }
    }
}

/// Return true if every binary in `bins` is on PATH.
pub fn check_all(bins: &[&str]) -> bool {
    bins.iter().all(|b| which::which(b).is_ok())
}
