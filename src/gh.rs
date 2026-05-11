//! GitHub integration — repo creation, issue/label scaffolding, remotes.
//!
//! All `gh` invocations run under the **marauder-os** identity, with the
//! token fetched from 1Password (`op item get github-marauder`) and injected
//! as `GH_TOKEN` per child process. `git` operations use SSH (key already
//! provisioned for `marauder-os`).
//!
//! Phase 1 / Chunk 2 of the Tengu wizard.

use std::path::Path;

use anyhow::{Context, Result, bail};
use tokio::process::Command;

use crate::archetype::StarterIssue;

/// Context for `gh` operations — token + identity.
pub struct GhCtx {
    /// `GH_TOKEN` value to inject (marauder-os PAT).
    token: String,
    /// GitHub owner the new repo lands under (e.g. `aladac` or `saiden-dev`).
    pub owner: String,
}

impl GhCtx {
    /// Build a context by pulling the `github-marauder` token from 1Password.
    ///
    /// Requires an active `op` session — if `op` isn't signed in or the
    /// item is missing, returns an actionable error.
    pub async fn from_1password(owner: String) -> Result<Self> {
        let out = Command::new("op")
            .args([
                "item",
                "get",
                "github-marauder",
                "--vault",
                "DEV",
                "--fields",
                "label=password",
                "--reveal",
            ])
            .output()
            .await
            .context("spawning `op` — is the 1Password CLI installed?")?;
        if !out.status.success() {
            let stderr = String::from_utf8_lossy(&out.stderr);
            bail!(
                "op item get failed: {stderr}\nhint: run `op signin` and retry"
            );
        }
        let token = String::from_utf8(out.stdout)
            .context("op output was not utf-8")?
            .trim()
            .to_string();
        if token.is_empty() {
            bail!("github-marauder token came back empty — check the 1Password item");
        }
        Ok(Self { token, owner })
    }

    /// Build a context with an explicit token (useful for tests / CI).
    pub fn from_token(token: String, owner: String) -> Self {
        Self { token, owner }
    }

    /// Run a `gh` command with `GH_TOKEN` injected. Returns trimmed stdout.
    async fn run(&self, args: &[&str], cwd: Option<&Path>) -> Result<String> {
        let mut cmd = Command::new("gh");
        cmd.args(args).env("GH_TOKEN", &self.token);
        if let Some(d) = cwd {
            cmd.current_dir(d);
        }
        let out = cmd
            .output()
            .await
            .with_context(|| format!("spawning `gh {}`", args.join(" ")))?;
        if !out.status.success() {
            let stderr = String::from_utf8_lossy(&out.stderr);
            let stdout = String::from_utf8_lossy(&out.stdout);
            bail!(
                "gh {} failed (status {}):\nstderr: {stderr}\nstdout: {stdout}",
                args.join(" "),
                out.status
            );
        }
        Ok(String::from_utf8_lossy(&out.stdout).trim().to_string())
    }

    /// Fully-qualified repo identifier (`owner/name`).
    pub fn repo(&self, name: &str) -> String {
        format!("{}/{}", self.owner, name)
    }
}

/// Stage + commit everything in `app_path` as the initial commit.
///
/// Idempotent: if the working tree is clean, returns Ok without erroring.
pub async fn stage_initial_commit(app_path: &Path, message: &str) -> Result<()> {
    let add = Command::new("git")
        .args(["add", "-A"])
        .current_dir(app_path)
        .status()
        .await
        .context("spawning `git add`")?;
    if !add.success() {
        bail!("git add -A failed");
    }

    // `git commit` returns non-zero if nothing to commit. Tolerate that —
    // `rails new` already creates an initial commit in some configurations.
    let commit = Command::new("git")
        .args(["commit", "-m", message, "--allow-empty"])
        .current_dir(app_path)
        .status()
        .await
        .context("spawning `git commit`")?;
    if !commit.success() {
        bail!("git commit failed");
    }
    Ok(())
}

/// Create a new GitHub repo from the local checkout via `gh repo create`.
///
/// Uses `--source=.` so `gh` infers the working tree, sets `origin`, and
/// pushes the first commit in one shot. Returns the repo's HTML URL.
pub async fn create_repo(
    gh: &GhCtx,
    app_path: &Path,
    name: &str,
    description: &str,
    private: bool,
) -> Result<String> {
    let target = gh.repo(name);
    let visibility = if private { "--private" } else { "--public" };
    let args = [
        "repo",
        "create",
        &target,
        "--source=.",
        "--remote=origin",
        "--push",
        visibility,
        "--description",
        description,
    ];
    gh.run(&args, Some(app_path)).await?;
    Ok(format!("https://github.com/{target}"))
}

/// Create (or update) a label on the repo. Idempotent — `--force` overwrites
/// if the label already exists.
pub async fn create_label(
    gh: &GhCtx,
    repo: &str,
    name: &str,
    color: &str,
    description: &str,
) -> Result<()> {
    gh.run(
        &[
            "label",
            "create",
            name,
            "--repo",
            repo,
            "--color",
            color,
            "--description",
            description,
            "--force",
        ],
        None,
    )
    .await?;
    Ok(())
}

/// Create a single issue. Returns the issue's HTML URL.
pub async fn create_issue(gh: &GhCtx, repo: &str, issue: &StarterIssue) -> Result<String> {
    let labels = issue.labels.join(",");
    let url = gh
        .run(
            &[
                "issue",
                "create",
                "--repo",
                repo,
                "--title",
                &issue.title,
                "--body",
                &issue.body,
                "--label",
                &labels,
            ],
            None,
        )
        .await?;
    Ok(url)
}

/// Add a `tengu` git remote pointing at `<host><name>.git`.
pub async fn add_tengu_remote(
    app_path: &Path,
    tengu_host: &str,
    name: &str,
) -> Result<()> {
    let url = format!("{tengu_host}{name}.git");
    let status = Command::new("git")
        .args(["remote", "add", "tengu", &url])
        .current_dir(app_path)
        .status()
        .await
        .context("spawning `git remote add`")?;
    if !status.success() {
        bail!("git remote add tengu failed");
    }
    Ok(())
}

/// The conventional Tengu wizard label set. Colors are GitHub hex (no `#`).
pub fn default_labels() -> Vec<(&'static str, &'static str, &'static str)> {
    vec![
        ("bootstrap", "B0E5A4", "Starter issues from tengu-wizard"),
        ("flux-pickup", "FFA500", "For the flux marauder-agent worker"),
        ("m-pickup", "FF8C00", "For the m marauder-agent worker"),
        ("ui", "F5C71A", "UI / styling work"),
        ("auth", "5319E7", "Authentication & sessions"),
        ("ci", "0E8A16", "CI / CD"),
        ("docs", "0075CA", "Documentation"),
    ]
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn gh_ctx_repo_concats() {
        let ctx = GhCtx::from_token("fake".into(), "aladac".into());
        assert_eq!(ctx.repo("my-app"), "aladac/my-app");
    }

    #[test]
    fn default_labels_include_pickup_labels() {
        let labels = default_labels();
        let names: Vec<&str> = labels.iter().map(|(n, _, _)| *n).collect();
        assert!(names.contains(&"flux-pickup"));
        assert!(names.contains(&"m-pickup"));
        assert!(names.contains(&"bootstrap"));
    }
}
