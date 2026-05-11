//! Loremaster — AI-assisted Q&A flow for the wizard.
//!
//! Asks the user a single free-text "describe your app" question, then
//! shells out to `claude --print --output-format json --json-schema ...`
//! to get a structured recommendation (archetype + name + colour + style).
//!
//! Falls back gracefully if `claude` isn't available — the caller just
//! drops back into manual prompts.

use anyhow::{Context, Result, bail};
use serde::{Deserialize, Serialize};
use tokio::process::Command;

use crate::archetype::registry;

/// One round of Loremaster output.
#[derive(Debug, Clone, Deserialize, Serialize)]
pub struct Recommendations {
    /// Archetype slug (must match a registered archetype name).
    pub archetype: String,
    /// Kebab-case project name.
    pub name: String,
    /// Primary palette colour.
    pub primary_color: String,
    /// One-paragraph why-this-fits.
    pub rationale: String,
    /// One-line stylistic direction (cozy / brutalist / corporate / etc.).
    #[serde(default)]
    pub style_notes: String,
}

/// System prompt anchoring the model to BT's voice + the wizard's surface.
const SYSTEM_PROMPT: &str = "\
You are BT-7274, helping Pilot bootstrap a new app on Tengu PaaS via the tengu-wizard. \
The user has described their app in plain English. Recommend ONE concrete bootstrap configuration. \
Be opinionated, terse, evocative. No hedging.\n\n\
Output JSON matching the provided schema. The `rationale` field is one paragraph; the `style_notes` \
field is one line.";

/// Build the JSON Schema with archetype + colour enums sourced from the live registry.
///
/// Keeping the schema generator separate from the prompt means new archetypes / colours
/// get picked up automatically as the registry grows.
fn build_json_schema(colors: &[&str]) -> String {
    let archetypes: Vec<String> = registry().iter().map(|a| a.name().to_string()).collect();
    let arch_list = archetypes
        .iter()
        .map(|a| format!("\"{a}\""))
        .collect::<Vec<_>>()
        .join(",");
    let color_list = colors
        .iter()
        .map(|c| format!("\"{c}\""))
        .collect::<Vec<_>>()
        .join(",");
    format!(
        r#"{{
  "type": "object",
  "required": ["archetype", "name", "primary_color", "rationale", "style_notes"],
  "properties": {{
    "archetype": {{"type": "string", "enum": [{arch_list}]}},
    "name": {{"type": "string", "pattern": "^[a-z0-9]+(-[a-z0-9]+)*$", "minLength": 2, "maxLength": 40}},
    "primary_color": {{"type": "string", "enum": [{color_list}]}},
    "rationale": {{"type": "string", "minLength": 20}},
    "style_notes": {{"type": "string", "minLength": 5}}
  }}
}}"#
    )
}

/// Call `claude --print --json-schema ...` and parse `structured_output` field.
///
/// Requires `claude` (claude-code CLI) on PATH with an active session — uses
/// keychain OAuth, no API key plumbing needed. Cost per call is ~$0.4 today
/// (cached after first invocation); future: `--bare` + `ANTHROPIC_API_KEY`.
pub async fn ask_loremaster(description: &str, colors: &[&str]) -> Result<Recommendations> {
    let schema = build_json_schema(colors);
    let user_msg = format!("App description from user:\n\n{description}");

    let out = Command::new("claude")
        .args([
            "--print",
            "--output-format",
            "json",
            "--json-schema",
            &schema,
            "--append-system-prompt",
            SYSTEM_PROMPT,
        ])
        .arg(&user_msg)
        .output()
        .await
        .context("spawning `claude` — is claude-code installed and logged in?")?;
    if !out.status.success() {
        let stderr = String::from_utf8_lossy(&out.stderr);
        bail!("claude exited with status {}: {stderr}", out.status);
    }

    let envelope: serde_json::Value = serde_json::from_slice(&out.stdout)
        .context("parsing claude CLI envelope JSON")?;

    // Claude Code surfaces both a chatty `result` and the schema-validated
    // `structured_output`. We want the structured one.
    if envelope.get("is_error").and_then(|v| v.as_bool()) == Some(true) {
        let msg = envelope
            .get("result")
            .and_then(|v| v.as_str())
            .unwrap_or("(no detail)");
        bail!("claude API error: {msg}");
    }

    let structured = envelope
        .get("structured_output")
        .context("claude response missing `structured_output` — schema validation may have failed")?;
    let recs: Recommendations = serde_json::from_value(structured.clone())
        .context("structured_output didn't match Recommendations shape")?;

    Ok(recs)
}

/// True if `claude` is on PATH. The wizard uses this to decide whether to
/// offer Loremaster mode at all.
pub fn loremaster_available() -> bool {
    which::which("claude").is_ok()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn schema_includes_known_archetypes_and_colors() {
        let schema = build_json_schema(&["blue", "green"]);
        assert!(schema.contains("\"rails-8\""));
        assert!(schema.contains("\"blue\""));
        assert!(schema.contains("\"green\""));
        // Hyphen-allowing kebab pattern present.
        assert!(schema.contains("^[a-z0-9]+(-[a-z0-9]+)*$"));
    }

    #[test]
    fn recommendations_round_trip() {
        let r = Recommendations {
            archetype: "rails-8".into(),
            name: "test-app".into(),
            primary_color: "blue".into(),
            rationale: "Because reasons".into(),
            style_notes: "Clean".into(),
        };
        let json = serde_json::to_string(&r).unwrap();
        let back: Recommendations = serde_json::from_str(&json).unwrap();
        assert_eq!(back.name, "test-app");
        assert_eq!(back.primary_color, "blue");
    }
}
