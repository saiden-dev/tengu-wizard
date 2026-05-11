//! Interactive wizard flow — prompts user, runs scaffold + overlay, inits git.
//!
//! GitHub repo creation, project board, and starter issues are intentionally
//! deferred to a later chunk.

use std::process::Command;

use anyhow::{Context, Result, bail};
use console::style;
use dialoguer::{Confirm, Input, Select, theme::ColorfulTheme};
use indicatif::{ProgressBar, ProgressStyle};

use crate::archetype::{Archetype, WizardCtx, registry};
use crate::cli::validate_name;
use crate::gh::{self, GhCtx};
use crate::prereq::check_all;
use crate::qa::{self, Recommendations};

const COLORS: &[&str] = &["blue", "green", "red", "orange"];
const DEFAULT_TENGU_HOST: &str = "tengu@tengu.host:";
const DEFAULT_GH_OWNER: &str = "saiden-dev";
const INITIAL_COMMIT_MSG: &str = "Initial commit (tengu-wizard bootstrap)";

/// Options forwarded from the CLI to the wizard entry point. Any `None` /
/// default value falls back to an interactive prompt; setting all fields
/// makes the wizard non-interactive (handy for scripted demos + CI).
#[derive(Debug, Default)]
pub struct NewOpts {
    pub name: Option<String>,
    pub archetype: Option<String>,
    pub primary_color: Option<String>,
    pub tengu_host: Option<String>,
    pub gh_owner: Option<String>,
    pub gh_private: bool,
    pub no_gh: bool,
    pub yes: bool,
    /// Force-enable Loremaster Q&A (no interactive opt-in prompt).
    pub ai: bool,
    /// Force-disable Loremaster Q&A even if available.
    pub no_ai: bool,
}

/// Top-level entry for `tengu-wizard new`.
#[allow(clippy::too_many_lines)]
pub async fn run_new(opts: NewOpts) -> Result<()> {
    let theme = ColorfulTheme::default();
    print_banner();

    // 0. Loremaster opt-in. If --ai is set: always run. If --no-ai: skip silently.
    //    Else: ask interactively if `claude` is available.
    let recs: Option<Recommendations> = if opts.no_ai {
        None
    } else if opts.ai || (qa::loremaster_available() && opts.name.is_none()
        && Confirm::with_theme(&theme)
            .with_prompt("Want BT to AI-recommend the setup from a one-line description?")
            .default(true)
            .interact()?)
    {
        ask_loremaster_round(&theme).await.ok()
    } else {
        None
    };

    if let Some(r) = &recs {
        print_recommendations(r);
    }

    // 1. Pick archetype.
    let archetypes = registry();
    let preset_archetype = opts.archetype.as_deref().or_else(|| recs.as_ref().map(|r| r.archetype.as_str()));
    let idx = if let Some(slug) = preset_archetype {
        archetypes
            .iter()
            .position(|a| a.name() == slug)
            .with_context(|| format!("unknown archetype: {slug}"))?
    } else if archetypes.len() == 1 {
        println!(
            "{} {}",
            style("Archetype:").dim(),
            style(archetypes[0].description()).cyan()
        );
        0
    } else {
        Select::with_theme(&theme)
            .with_prompt("What archetype?")
            .items(
                &archetypes
                    .iter()
                    .map(|a| a.description())
                    .collect::<Vec<_>>(),
            )
            .default(0)
            .interact()?
    };
    let archetype = &archetypes[idx];

    // 2. App name (Loremaster recommendation can pre-fill).
    let name = match (opts.name.clone(), recs.as_ref().map(|r| r.name.clone())) {
        (Some(n), _) => {
            validate_name(&n).map_err(anyhow::Error::msg)?;
            n
        }
        (None, Some(rec_name)) => {
            // Pre-fill but let Pilot edit.
            Input::with_theme(&theme)
                .with_prompt("App name (kebab-case)")
                .default(rec_name)
                .validate_with(|input: &String| validate_name(input))
                .interact_text()?
        }
        (None, None) => prompt_name(&theme, None)?,
    };

    // 3. Primary color. Loremaster recommendation seeds default.
    let preset_color = opts
        .primary_color
        .clone()
        .or_else(|| recs.as_ref().map(|r| r.primary_color.clone()));
    let primary_color = if let Some(c) = preset_color {
        if !COLORS.contains(&c.as_str()) {
            bail!(
                "unknown primary color: {c}. Allowed: {}",
                COLORS.join(", ")
            );
        }
        // If we came from --primary-color flag, accept silently.
        // If we came from Loremaster, let Pilot confirm/swap.
        if opts.primary_color.is_some() {
            c
        } else {
            let default_idx = COLORS.iter().position(|x| **x == c).unwrap_or(0);
            let color_idx = Select::with_theme(&theme)
                .with_prompt("Primary color?")
                .items(COLORS)
                .default(default_idx)
                .interact()?;
            COLORS[color_idx].to_string()
        }
    } else {
        let color_idx = Select::with_theme(&theme)
            .with_prompt("Primary color?")
            .items(COLORS)
            .default(0)
            .interact()?;
        COLORS[color_idx].to_string()
    };

    // 4. Tengu host.
    let tengu_host = if let Some(h) = opts.tengu_host {
        h
    } else {
        Input::with_theme(&theme)
            .with_prompt("Tengu host?")
            .default(DEFAULT_TENGU_HOST.to_string())
            .interact_text()?
    };

    // 5. GitHub: enabled? owner? visibility?
    let gh_enabled = if opts.no_gh {
        false
    } else if opts.gh_owner.is_some() {
        true
    } else {
        Confirm::with_theme(&theme)
            .with_prompt("Create GitHub repo (as marauder-os)?")
            .default(true)
            .interact()?
    };
    let (gh_owner, gh_private) = if gh_enabled {
        let owner = if let Some(o) = opts.gh_owner.clone() {
            o
        } else {
            Input::with_theme(&theme)
                .with_prompt("GitHub owner (user or org)")
                .default(DEFAULT_GH_OWNER.to_string())
                .interact_text()?
        };
        let private = if opts.gh_private {
            true
        } else if opts.gh_owner.is_some() {
            false
        } else {
            Confirm::with_theme(&theme)
                .with_prompt("Private repo?")
                .default(false)
                .interact()?
        };
        (owner, private)
    } else {
        (DEFAULT_GH_OWNER.to_string(), false)
    };

    // 6. Context + confirmation.
    let ctx = WizardCtx {
        name: name.clone(),
        target_dir: std::env::current_dir().context("reading cwd")?,
        primary_color,
        tengu_host,
        gh_owner,
        gh_private,
        gh_enabled,
    };
    print_summary(archetype.as_ref(), &ctx);
    if !opts.yes
        && !Confirm::with_theme(&theme)
            .with_prompt("Proceed?")
            .default(true)
            .interact()?
    {
        println!("{}", style("Aborted.").yellow());
        return Ok(());
    }

    // 7. Prereqs.
    let mut prereqs = archetype.prerequisites();
    if ctx.gh_enabled {
        prereqs.extend_from_slice(&["gh", "op"]);
    }
    if !check_all(&prereqs) {
        bail!(
            "missing prerequisites: {:?} — run `tengu-wizard check` for details",
            prereqs
        );
    }

    // 8. Run the pipeline.
    execute(archetype.as_ref(), &ctx).await?;

    // 9. Next-steps banner.
    print_next_steps(&ctx);
    Ok(())
}

fn prompt_name(theme: &ColorfulTheme, preset: Option<String>) -> Result<String> {
    if let Some(name) = preset {
        validate_name(&name).map_err(anyhow::Error::msg)?;
        return Ok(name);
    }
    let name: String = Input::with_theme(theme)
        .with_prompt("App name (kebab-case)")
        .validate_with(|input: &String| validate_name(input))
        .interact_text()?;
    Ok(name)
}

/// Ask Pilot for a free-text description, run Loremaster, return recs.
async fn ask_loremaster_round(theme: &ColorfulTheme) -> Result<Recommendations> {
    println!();
    println!("{}", style("Loremaster — BT-driven Q&A").bold().underlined());
    println!("{}", style("Describe your app in one paragraph. What does it do? Who uses it? What feeling should it have?").dim());
    let description: String = Input::with_theme(theme)
        .with_prompt("App description")
        .interact_text()?;
    if description.trim().is_empty() {
        bail!("empty description — skipping Loremaster");
    }
    println!("{}", style("  thinking…").dim());
    let recs = qa::ask_loremaster(&description, COLORS).await?;
    Ok(recs)
}

/// Print Loremaster's recommendation banner.
fn print_recommendations(r: &Recommendations) {
    println!();
    println!("{}", style("Loremaster recommendation").bold().underlined());
    println!("  {}: {}", style("archetype").dim(), style(&r.archetype).cyan());
    println!("  {}: {}", style("name").dim(), style(&r.name).cyan());
    println!("  {}: {}", style("color").dim(), style(&r.primary_color).cyan());
    println!("  {}: {}", style("style").dim(), style(&r.style_notes).cyan());
    println!();
    println!("  {} {}", style("why:").dim(), style(&r.rationale).italic());
    println!();
    println!("  {}", style("You can override any of these in the next prompts.").dim());
    println!();
}

fn print_banner() {
    println!();
    println!("{}", style("  tengu-wizard").cyan().bold());
    println!("{}", style("  bootstrap a Tengu app").dim());
    println!();
}

fn print_summary(archetype: &dyn Archetype, ctx: &WizardCtx) {
    println!();
    println!("{}", style("Summary").bold().underlined());
    println!("  {}: {}", style("archetype").dim(), archetype.description());
    println!("  {}: {}", style("name").dim(), ctx.name);
    println!("  {}: {}", style("color").dim(), ctx.primary_color);
    println!("  {}: {}", style("tengu host").dim(), ctx.tengu_host);
    if ctx.gh_enabled {
        println!(
            "  {}: {}/{} ({})",
            style("github").dim(),
            ctx.gh_owner,
            ctx.name,
            if ctx.gh_private { "private" } else { "public" }
        );
    } else {
        println!("  {}: {}", style("github").dim(), style("(skipped)").yellow());
    }
    println!(
        "  {}: {}",
        style("target").dim(),
        ctx.app_path().display()
    );
    println!();
}

async fn execute(archetype: &dyn Archetype, ctx: &WizardCtx) -> Result<()> {
    let spinner_style = ProgressStyle::with_template("{spinner:.cyan} {msg}")
        .unwrap_or_else(|_| ProgressStyle::default_spinner());

    // Step 1 — scaffold the upstream app.
    let pb = ProgressBar::new_spinner();
    pb.set_style(spinner_style.clone());
    pb.set_message("scaffolding upstream app...");
    pb.enable_steady_tick(std::time::Duration::from_millis(80));
    archetype.scaffold(ctx)?;
    pb.finish_with_message(style("scaffold complete").green().to_string());

    // Step 2 — apply the Tengu overlay.
    let pb = ProgressBar::new_spinner();
    pb.set_style(spinner_style.clone());
    pb.set_message("applying Tengu overlay...");
    pb.enable_steady_tick(std::time::Duration::from_millis(80));
    archetype.apply_overlay(ctx)?;
    pb.finish_with_message(style("overlay applied").green().to_string());

    // Step 3 — ensure git is initialised (rails new already did this; idempotent).
    let pb = ProgressBar::new_spinner();
    pb.set_style(spinner_style.clone());
    pb.set_message("initializing git...");
    pb.enable_steady_tick(std::time::Duration::from_millis(80));
    git_init(&ctx.app_path())?;
    pb.finish_with_message(style("git initialized").green().to_string());

    // Step 4 — add Tengu git remote (so `git push tengu main` works post-bootstrap).
    let pb = ProgressBar::new_spinner();
    pb.set_style(spinner_style.clone());
    pb.set_message("wiring tengu remote...");
    pb.enable_steady_tick(std::time::Duration::from_millis(80));
    if let Err(e) = gh::add_tengu_remote(&ctx.app_path(), &ctx.tengu_host, &ctx.name).await {
        pb.finish_with_message(
            style(format!("tengu remote skipped ({e})")).yellow().to_string(),
        );
    } else {
        pb.finish_with_message(style("tengu remote added").green().to_string());
    }

    // Step 5 — GitHub (optional). Stage commit, create repo, labels, issues.
    if ctx.gh_enabled {
        execute_github(archetype, ctx, &spinner_style).await?;
    } else {
        println!(
            "  {}",
            style("(github step skipped per wizard config)").yellow()
        );
    }

    Ok(())
}

async fn execute_github(
    archetype: &dyn Archetype,
    ctx: &WizardCtx,
    spinner_style: &ProgressStyle,
) -> Result<()> {
    // 5a — pull the marauder-os token from 1Password.
    let pb = ProgressBar::new_spinner();
    pb.set_style(spinner_style.clone());
    pb.set_message("fetching marauder-os token from 1Password...");
    pb.enable_steady_tick(std::time::Duration::from_millis(80));
    let gh_ctx = GhCtx::from_1password(ctx.gh_owner.clone())
        .await
        .context("fetching github-marauder token from 1Password")?;
    pb.finish_with_message(style("token loaded").green().to_string());

    // 5b — stage + commit. rails new typically commits already; this absorbs the overlay.
    let pb = ProgressBar::new_spinner();
    pb.set_style(spinner_style.clone());
    pb.set_message("staging initial commit...");
    pb.enable_steady_tick(std::time::Duration::from_millis(80));
    gh::stage_initial_commit(&ctx.app_path(), INITIAL_COMMIT_MSG).await?;
    pb.finish_with_message(style("initial commit staged").green().to_string());

    // 5c — create repo via `gh repo create --source=. --push`.
    let pb = ProgressBar::new_spinner();
    pb.set_style(spinner_style.clone());
    pb.set_message("creating GitHub repo...");
    pb.enable_steady_tick(std::time::Duration::from_millis(80));
    let description = format!(
        "{} — bootstrapped via tengu-wizard",
        archetype.description()
    );
    let repo_url = gh::create_repo(
        &gh_ctx,
        &ctx.app_path(),
        &ctx.name,
        &description,
        ctx.gh_private,
    )
    .await?;
    pb.finish_with_message(style(format!("repo created: {repo_url}")).green().to_string());

    // 5d — labels.
    let repo = gh_ctx.repo(&ctx.name);
    let pb = ProgressBar::new_spinner();
    pb.set_style(spinner_style.clone());
    pb.set_message("creating labels...");
    pb.enable_steady_tick(std::time::Duration::from_millis(80));
    for (name, color, description) in gh::default_labels() {
        gh::create_label(&gh_ctx, &repo, name, color, description)
            .await
            .with_context(|| format!("creating label {name}"))?;
    }
    pb.finish_with_message(style("labels ready").green().to_string());

    // 5e — starter issues.
    let pb = ProgressBar::new_spinner();
    pb.set_style(spinner_style.clone());
    pb.set_message("opening starter issues...");
    pb.enable_steady_tick(std::time::Duration::from_millis(80));
    let issues = archetype.starter_issues();
    let mut created_issues = Vec::with_capacity(issues.len());
    for issue in &issues {
        let created = gh::create_issue(&gh_ctx, &repo, issue)
            .await
            .with_context(|| format!("creating issue: {}", issue.title))?;
        created_issues.push((issue.title.clone(), created));
    }
    pb.finish_with_message(
        style(format!("{} issues opened", created_issues.len()))
            .green()
            .to_string(),
    );

    // Echo issue list.
    for (title, ci) in &created_issues {
        println!("  {} {} {}", style("•").dim(), style(title).cyan(), style(&ci.url).dim());
    }

    // 5f — Project V2 board: lookup owner node id, create project, attach issues.
    //      This is what makes the new repo SWARM-pollable.
    let pb = ProgressBar::new_spinner();
    pb.set_style(spinner_style.clone());
    pb.set_message("resolving owner GraphQL node id...");
    pb.enable_steady_tick(std::time::Duration::from_millis(80));
    let owner_node_id = gh::lookup_owner_node_id(&gh_ctx, &ctx.gh_owner)
        .await
        .with_context(|| format!("resolving node id for {}", ctx.gh_owner))?;
    pb.finish_with_message(style("owner resolved").green().to_string());

    let pb = ProgressBar::new_spinner();
    pb.set_style(spinner_style.clone());
    pb.set_message("creating Project V2 board...");
    pb.enable_steady_tick(std::time::Duration::from_millis(80));
    let project_title = format!("{} — bootstrap", ctx.name);
    let project = gh::create_project_v2(&gh_ctx, &owner_node_id, &project_title)
        .await
        .context("creating Project V2 board")?;
    pb.finish_with_message(
        style(format!("project #{} created: {}", project.number, project.url))
            .green()
            .to_string(),
    );

    let pb = ProgressBar::new_spinner();
    pb.set_style(spinner_style.clone());
    pb.set_message("adding issues to project board...");
    pb.enable_steady_tick(std::time::Duration::from_millis(80));
    for (title, ci) in &created_issues {
        gh::add_issue_to_project(&gh_ctx, &project.id, &ci.node_id)
            .await
            .with_context(|| format!("adding issue '{title}' to project"))?;
    }
    pb.finish_with_message(
        style(format!("{} issues attached to project", created_issues.len()))
            .green()
            .to_string(),
    );

    // Echo the project URL prominently — this is the SWARM polling target.
    println!();
    println!(
        "  {} {} {}",
        style("project board").bold(),
        style("→").dim(),
        style(&project.url).cyan().underlined()
    );
    println!(
        "  {} (SWARM polls this board; project_id = {})",
        style("ready for SWARM pickup").dim(),
        style(&project.id).dim()
    );

    Ok(())
}

fn git_init(app_path: &std::path::Path) -> Result<()> {
    // `rails new` already runs `git init`; this is idempotent and safe.
    let status = Command::new("git")
        .arg("init")
        .arg("-q")
        .current_dir(app_path)
        .status()
        .context("spawning `git init`")?;
    if !status.success() {
        bail!("`git init` failed with status {status}");
    }
    Ok(())
}

fn print_next_steps(ctx: &WizardCtx) {
    println!();
    println!("{}", style("Next steps").bold().underlined());
    println!("  cd {}", ctx.name);
    println!("  bin/dev                # run locally");
    if ctx.gh_enabled {
        println!(
            "  open https://github.com/{}/{}/issues",
            ctx.gh_owner, ctx.name
        );
    }
    println!(
        "  tengu create {}        # provision the app on tengu",
        ctx.name
    );
    println!(
        "  git push tengu main    # deploy via {}{}.git",
        ctx.tengu_host, ctx.name
    );
    println!();
    println!(
        "  {} Assign the `flux-pickup` issue to kick the worker loop.",
        style("→").cyan()
    );
    if ctx.gh_enabled {
        println!(
            "  {} Move the first issue's Status to 'Ready' on the project board to trigger SWARM.",
            style("→").cyan()
        );
    }
    println!();
}
