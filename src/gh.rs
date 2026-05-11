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

/// A created issue's identifying handles — URL for humans, node_id for GraphQL.
#[derive(Debug, Clone)]
pub struct CreatedIssue {
    /// Issue's HTML URL.
    pub url: String,
    /// GraphQL node ID (needed to add the issue to a Project V2).
    pub node_id: String,
    /// Issue number within the repo.
    pub number: u64,
}

/// Create a single issue. Returns URL + node_id + issue number.
///
/// First runs `gh issue create` (which only echoes the URL), then queries
/// the freshly-created issue via the REST API to get the node_id needed
/// for Project V2 linkage.
pub async fn create_issue(gh: &GhCtx, repo: &str, issue: &StarterIssue) -> Result<CreatedIssue> {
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
    let number = parse_issue_number(&url)
        .with_context(|| format!("can't parse issue number from URL: {url}"))?;
    let detail = gh
        .run(
            &[
                "api",
                &format!("repos/{repo}/issues/{number}"),
                "--jq",
                ".node_id",
            ],
            None,
        )
        .await?;
    Ok(CreatedIssue {
        url,
        node_id: detail.trim().to_string(),
        number,
    })
}

/// Parse the issue number from a GitHub issue URL.
fn parse_issue_number(url: &str) -> Option<u64> {
    url.rsplit('/').next().and_then(|n| n.parse().ok())
}

/// Look up the GraphQL node ID for an org or user login.
///
/// Tries `organization(login:)` first, falls back to `user(login:)` so the
/// caller doesn't need to know which it is.
pub async fn lookup_owner_node_id(gh: &GhCtx, login: &str) -> Result<String> {
    // Try org first.
    let q_org = format!(r#"{{organization(login: "{login}") {{ id }}}}"#);
    if let Ok(out) = gh
        .run(&["api", "graphql", "-f", &format!("query={q_org}"), "--jq", ".data.organization.id"], None)
        .await
    {
        let trimmed = out.trim();
        if !trimmed.is_empty() && trimmed != "null" {
            return Ok(trimmed.to_string());
        }
    }
    // Fall back to user.
    let q_user = format!(r#"{{user(login: "{login}") {{ id }}}}"#);
    let out = gh
        .run(&["api", "graphql", "-f", &format!("query={q_user}"), "--jq", ".data.user.id"], None)
        .await?;
    let trimmed = out.trim();
    if trimmed.is_empty() || trimmed == "null" {
        bail!("no organization or user found with login {login}");
    }
    Ok(trimmed.to_string())
}

/// Created project handle.
#[derive(Debug, Clone)]
pub struct CreatedProject {
    /// GraphQL node ID (used for downstream addProjectV2ItemById calls).
    pub id: String,
    /// Project number (used in the URL).
    pub number: u64,
    /// HTML URL.
    pub url: String,
}

/// Create a new Project V2 board for the given owner.
///
/// GitHub auto-populates default fields (Title, Status, Assignees, Labels,
/// etc.) so the board is usable without further configuration.
pub async fn create_project_v2(
    gh: &GhCtx,
    owner_node_id: &str,
    title: &str,
) -> Result<CreatedProject> {
    let mutation = format!(
        r#"mutation {{
            createProjectV2(input: {{ ownerId: "{owner_node_id}", title: "{title}" }}) {{
                projectV2 {{ id number url }}
            }}
        }}"#
    );
    let out = gh
        .run(
            &[
                "api",
                "graphql",
                "-f",
                &format!("query={mutation}"),
                "--jq",
                ".data.createProjectV2.projectV2",
            ],
            None,
        )
        .await?;
    let v: serde_json::Value = serde_json::from_str(&out)
        .context("parsing createProjectV2 response")?;
    let id = v["id"]
        .as_str()
        .context("missing id on createProjectV2")?
        .to_string();
    let number = v["number"]
        .as_u64()
        .context("missing number on createProjectV2")?;
    let url = v["url"]
        .as_str()
        .context("missing url on createProjectV2")?
        .to_string();
    Ok(CreatedProject { id, number, url })
}

/// Add an issue (or PR) to a Project V2 board.
pub async fn add_issue_to_project(
    gh: &GhCtx,
    project_id: &str,
    issue_node_id: &str,
) -> Result<()> {
    let mutation = format!(
        r#"mutation {{
            addProjectV2ItemById(input: {{ projectId: "{project_id}", contentId: "{issue_node_id}" }}) {{
                item {{ id }}
            }}
        }}"#
    );
    gh.run(
        &["api", "graphql", "-f", &format!("query={mutation}")],
        None,
    )
    .await?;
    Ok(())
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
