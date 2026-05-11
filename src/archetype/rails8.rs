//! Rails 8 + Tengu archetype.
//!
//! `scaffold` invokes `rails new` with the conventional Tengu defaults.
//! `apply_overlay` walks the embedded `templates/rails-8/` tree, renders any
//! `*.tera` files through Tera, and copies the rest verbatim.

use std::process::Command;

use anyhow::{Context, Result, bail};
use include_dir::{Dir, include_dir};
use tera::Tera;

use super::{Archetype, StarterIssue, WizardCtx};

/// Embedded template tree. `include_dir!` resolves at compile time relative to
/// `CARGO_MANIFEST_DIR`. A `.placeholder` file ships so the dir is never empty.
static TEMPLATES: Dir<'_> = include_dir!("$CARGO_MANIFEST_DIR/templates/rails-8");

pub struct Rails8;

impl Archetype for Rails8 {
    fn name(&self) -> &str {
        "rails-8"
    }

    fn description(&self) -> &str {
        "Rails 8 + Tengu overlay (sqlite3, tailwind, importmap)"
    }

    fn prerequisites(&self) -> Vec<&str> {
        vec!["ruby", "bundle", "rails"]
    }

    fn scaffold(&self, ctx: &WizardCtx) -> Result<()> {
        let status = Command::new("rails")
            .arg("new")
            .arg(&ctx.name)
            .arg("--database=sqlite3")
            .arg("--css=tailwind")
            .arg("--javascript=importmap")
            .current_dir(&ctx.target_dir)
            .status()
            .context("failed to spawn `rails new` — is rails on PATH?")?;
        if !status.success() {
            bail!("`rails new` exited with status {status}");
        }
        Ok(())
    }

    fn apply_overlay(&self, ctx: &WizardCtx) -> Result<()> {
        let app_path = ctx.app_path();
        if !app_path.exists() {
            bail!(
                "target app directory {} does not exist — scaffold step must run first",
                app_path.display()
            );
        }

        let mut tera = Tera::default();
        let tera_ctx = build_tera_ctx(ctx);

        render_dir(&TEMPLATES, &mut tera, &tera_ctx, &app_path)?;
        Ok(())
    }

    fn starter_issues(&self) -> Vec<StarterIssue> {
        vec![
            StarterIssue {
                title: "Bootstrap: wire Tengu deploy hooks".into(),
                body: "Connect Capistrano/Kamal config to the Tengu host. Verify a no-op deploy succeeds.".into(),
                labels: vec!["bootstrap".into(), "flux-pickup".into()],
            },
            StarterIssue {
                title: "Theme: apply primary color to layout".into(),
                body: "Wire the wizard-chosen primary color into Tailwind config and layout.".into(),
                labels: vec!["bootstrap".into(), "ui".into()],
            },
            StarterIssue {
                title: "Auth: scaffold initial user model".into(),
                body: "Generate a User model with email + password_digest. Add minimal session controller.".into(),
                labels: vec!["bootstrap".into(), "auth".into()],
            },
            StarterIssue {
                title: "CI: GitHub Actions for test + lint".into(),
                body: "Add a workflow that runs rspec/minitest + rubocop on push and PR.".into(),
                labels: vec!["bootstrap".into(), "ci".into()],
            },
            StarterIssue {
                title: "Docs: write a project README".into(),
                body: "Replace the default Rails README with a Tengu-flavoured one.".into(),
                labels: vec!["bootstrap".into(), "docs".into()],
            },
        ]
    }
}

fn build_tera_ctx(ctx: &WizardCtx) -> tera::Context {
    let mut t = tera::Context::new();
    // Variables the rails-8 overlay templates expect (per manifest.toml).
    t.insert("app_name", &ctx.name);
    t.insert("app_domain", &format!("{}.tengu.host", ctx.name));
    t.insert("primary_color", &ctx.primary_color);
    t.insert("tengu_host", &ctx.tengu_host);
    t.insert("author_email", &git_author_email().unwrap_or_else(|| "you@example.com".into()));
    // Legacy alias — earlier templates used `name`.
    t.insert("name", &ctx.name);
    t
}

/// Best-effort lookup of the local git author email. Returns `None` if git
/// isn't installed or has no `user.email` configured.
fn git_author_email() -> Option<String> {
    let out = std::process::Command::new("git")
        .args(["config", "--get", "user.email"])
        .output()
        .ok()?;
    if !out.status.success() {
        return None;
    }
    let email = String::from_utf8(out.stdout).ok()?.trim().to_string();
    if email.is_empty() { None } else { Some(email) }
}

/// Walk an embedded [`Dir`] and render every entry into `out_root`.
/// `*.tera` files are run through Tera (extension stripped); everything else
/// (except the `.placeholder` sentinel) is copied verbatim.
fn render_dir(
    dir: &Dir<'_>,
    tera: &mut Tera,
    tera_ctx: &tera::Context,
    out_root: &std::path::Path,
) -> Result<()> {
    for entry in dir.entries() {
        match entry {
            include_dir::DirEntry::Dir(sub) => render_dir(sub, tera, tera_ctx, out_root)?,
            include_dir::DirEntry::File(f) => {
                let rel = f.path();
                if rel.file_name().and_then(|s| s.to_str()) == Some(".placeholder") {
                    continue;
                }
                let (dest_rel, rendered) = if rel.extension().and_then(|s| s.to_str()) == Some("tera") {
                    let src = std::str::from_utf8(f.contents())
                        .with_context(|| format!("template {} is not utf-8", rel.display()))?;
                    let name = rel.to_string_lossy().into_owned();
                    tera.add_raw_template(&name, src)
                        .with_context(|| format!("registering template {name}"))?;
                    let out = tera
                        .render(&name, tera_ctx)
                        .with_context(|| format!("rendering template {name}"))?;
                    (rel.with_extension(""), out.into_bytes())
                } else {
                    (rel.to_path_buf(), f.contents().to_vec())
                };

                let dest = out_root.join(&dest_rel);
                if let Some(parent) = dest.parent() {
                    std::fs::create_dir_all(parent)
                        .with_context(|| format!("creating {}", parent.display()))?;
                }
                std::fs::write(&dest, &rendered)
                    .with_context(|| format!("writing {}", dest.display()))?;
            }
        }
    }
    Ok(())
}
