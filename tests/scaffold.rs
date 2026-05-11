//! Scaffold integration test.
//!
//! Marked `#[ignore]` because `rails` may not be available in CI / minimal
//! environments. Run explicitly with:
//!     cargo test --test scaffold -- --ignored

use std::process::Command;

use tengu_wizard::archetype::{WizardCtx, find};

/// Stand up a Rails 8 app in a tempdir + apply the Tengu overlay.
#[test]
#[ignore]
fn rails8_scaffold_creates_expected_files() {
    if which::which("rails").is_err() {
        eprintln!("skipping: `rails` not on PATH");
        return;
    }

    let tmp = tempfile::tempdir().expect("tempdir");
    let arch = find("rails-8").expect("rails-8 archetype registered");
    let ctx = WizardCtx {
        name: "smoke-app".into(),
        target_dir: tmp.path().to_path_buf(),
        primary_color: "blue".into(),
        tengu_host: "tengu@tengu.host:".into(),
        gh_owner: "aladac".into(),
        gh_private: false,
        gh_enabled: false,
    };

    arch.scaffold(&ctx).expect("scaffold");
    arch.apply_overlay(&ctx).expect("overlay");

    let app = ctx.app_path();
    assert!(app.exists(), "app dir created");
    assert!(app.join("Gemfile").exists(), "Gemfile generated");
    assert!(
        app.join("config").join("application.rb").exists(),
        "Rails config present"
    );
}

/// Light unit-style check that we can build a WizardCtx and resolve paths
/// without invoking `rails` — always runs.
#[test]
fn wizard_ctx_app_path_joins_correctly() {
    let tmp = tempfile::tempdir().expect("tempdir");
    let ctx = WizardCtx {
        name: "foo-bar".into(),
        target_dir: tmp.path().to_path_buf(),
        primary_color: "green".into(),
        tengu_host: "tengu@tengu.host:".into(),
        gh_owner: "aladac".into(),
        gh_private: false,
        gh_enabled: false,
    };
    assert_eq!(ctx.app_path(), tmp.path().join("foo-bar"));
}

/// Make sure the archetype registry is wired.
#[test]
fn registry_has_rails8() {
    let arch = find("rails-8").expect("rails-8 archetype registered");
    assert_eq!(arch.name(), "rails-8");
    assert!(!arch.prerequisites().is_empty());
    assert!(!arch.starter_issues().is_empty());
}

/// Suppress unused-import warnings on platforms where `Command` isn't used by
/// active tests.
#[allow(dead_code)]
fn _unused() {
    let _ = Command::new("true");
}
