//! Archetype abstraction — each scaffold flavour (Rails 8 + Tengu, Astro, ...)
//! implements the [`Archetype`] trait.

pub mod rails8;

use anyhow::Result;
use serde::{Deserialize, Serialize};
use std::path::PathBuf;

/// Context passed to archetype scaffold/overlay steps.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct WizardCtx {
    /// Project name (kebab-case). Becomes the directory name.
    pub name: String,
    /// Parent directory the app is created in.
    pub target_dir: PathBuf,
    /// Primary palette color name (blue / green / red / orange).
    pub primary_color: String,
    /// Tengu host string used for deploy hooks (e.g. `tengu@tengu.host:`).
    pub tengu_host: String,
    /// GitHub owner (user or org) that will own the new repo.
    pub gh_owner: String,
    /// If true, repo is created private; if false, public.
    pub gh_private: bool,
    /// If false, skip all GitHub operations (offline / local-only run).
    pub gh_enabled: bool,
}

impl WizardCtx {
    /// Absolute path to the generated app directory.
    pub fn app_path(&self) -> PathBuf {
        self.target_dir.join(&self.name)
    }
}

/// A starter issue created on the GitHub project board after scaffolding.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct StarterIssue {
    pub title: String,
    pub body: String,
    pub labels: Vec<String>,
}

/// Trait implemented by every scaffold flavour the wizard knows about.
pub trait Archetype: Send + Sync {
    /// Short identifier, e.g. `"rails-8"`.
    fn name(&self) -> &str;

    /// Human-readable description shown in the picker.
    fn description(&self) -> &str;

    /// Required external binaries (e.g. `["rails", "ruby", "bundle"]`).
    fn prerequisites(&self) -> Vec<&str>;

    /// Run the upstream generator (e.g. `rails new ...`) as a subprocess.
    fn scaffold(&self, ctx: &WizardCtx) -> Result<()>;

    /// Overlay the Tengu-specific templates on top of the scaffolded app.
    fn apply_overlay(&self, ctx: &WizardCtx) -> Result<()>;

    /// Starter issues to seed the project board with.
    fn starter_issues(&self) -> Vec<StarterIssue>;
}

/// Registry of all known archetypes. Currently single-entry; extensible.
pub fn registry() -> Vec<Box<dyn Archetype>> {
    vec![Box::new(rails8::Rails8)]
}

/// Look up an archetype by [`Archetype::name`].
pub fn find(name: &str) -> Option<Box<dyn Archetype>> {
    registry().into_iter().find(|a| a.name() == name)
}
