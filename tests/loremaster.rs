//! Loremaster integration smoke test — hits the real `claude` CLI.
//!
//! Marked `#[ignore]` because each run costs ~$0.4 and requires an active
//! claude-code session (keychain OAuth). Run explicitly:
//!     cargo test --test loremaster -- --ignored

#[tokio::test]
#[ignore = "hits live claude CLI; costs ~$0.4"]
async fn loremaster_recommends_for_book_tracking_app() {
    if which::which("claude").is_err() {
        eprintln!("skipping: claude not on PATH");
        return;
    }
    let description = "A small app for tracking books I'm reading and want to read. Cozy bookworm vibe, single user, minimal social features.";
    let colors = &["blue", "green", "red", "orange"];

    let recs = tengu_wizard::qa::ask_loremaster(description, colors)
        .await
        .expect("loremaster call");

    eprintln!("Loremaster output: {recs:#?}");
    assert_eq!(recs.archetype, "rails-8", "only archetype today");
    assert!(
        colors.contains(&recs.primary_color.as_str()),
        "primary color in palette: got {}",
        recs.primary_color
    );
    assert!(recs.name.chars().all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || c == '-'));
    assert!(!recs.rationale.is_empty(), "rationale non-empty");
}
