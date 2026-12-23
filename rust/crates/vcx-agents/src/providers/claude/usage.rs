//! Claude's subscription usage: Anthropic's usage endpoint, turned into the `rateLimits` Codex reports.

use super::api;
use serde_json::{Value, json};
use std::path::Path;

const USAGE_URL: &str = "https://api.anthropic.com/api/oauth/usage";
const REQUEST_SECONDS: u64 = 15;
const FIVE_HOURS_MINUTES: i64 = 300;
const SEVEN_DAYS_MINUTES: i64 = 10_080;

/// The usage windows as Codex's `rateLimits`: the five-hour window is the primary one, the week the secondary.
pub fn rate_limits(usage: &Value) -> Result<Value, String> {
    let mut limits = serde_json::Map::new();
    for (source, target, minutes) in [("five_hour", "primary", FIVE_HOURS_MINUTES), ("seven_day", "secondary", SEVEN_DAYS_MINUTES)] {
        // A window with no reset time is not running: his plan has no 5-hour limit, and Claude still sends it at 0%.
        let Some(window) = usage.get(source).filter(|window| !window.is_null() && !window["resets_at"].is_null()) else { continue };
        if !window["utilization"].is_number() {
            return Err("Usage unavailable: invalid Claude window.".into());
        }
        let mut rate = json!({"usedPercent": window["utilization"].as_f64().unwrap_or(0.0), "windowDurationMins": minutes});
        if let Some(reset) = window["resets_at"].as_str().and_then(|reset| reset.parse::<jiff::Timestamp>().ok()) {
            rate["resetsAt"] = (reset.as_millisecond() as f64 / 1000.0).into();
        }
        limits.insert(target.into(), rate);
    }
    if limits.is_empty() {
        return Err("Usage unavailable: Claude returned no usage windows.".into());
    }
    Ok(Value::Object(limits))
}

/// `home` is the profile's `CLAUDE_CONFIG_DIR`, `None` for `~/.claude`.
pub async fn read_usage(home: Option<&Path>, default: &Path) -> Result<Value, String> {
    let unavailable = || "Usage unavailable: sign in to this Claude profile.".to_owned();
    let token = api::access_token(home, default).await.ok_or_else(unavailable)?;
    let child = api::get(&token, &["--max-time", &REQUEST_SECONDS.to_string(), "-w", "\n%{http_code}"], USAGE_URL).await.map_err(|error| format!("Usage unavailable: {error}"))?;
    let output = child.wait_with_output().await.map_err(|error| format!("Usage unavailable: {error}"))?;
    let text = String::from_utf8_lossy(&output.stdout);
    let (body, status) = text.rsplit_once('\n').unwrap_or(("", &text));
    if status.trim() != "200" {
        return Err(format!("Usage unavailable: Claude returned HTTP {}.", status.trim()));
    }
    serde_json::from_str(body).map_err(|_| "Usage unavailable: invalid Claude response.".into())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn turns_claude_usage_windows_into_codex_rate_limits() {
        let usage = json!({"five_hour": {"utilization": 42.0, "resets_at": "2026-11-26T03:00:00.500000+00:00"}, "seven_day": null, "seven_day_opus": {"utilization": 1.0}});
        let weekly_only = json!({"five_hour": {"utilization": 0.0, "resets_at": null}, "seven_day": {"utilization": 72.0, "resets_at": "2026-11-26T03:00:00+00:00"}});

        let limits = rate_limits(&usage).unwrap();

        assert_eq!(Value::Object(limits.as_object().unwrap().clone()), json!({"primary": {"usedPercent": 42.0, "windowDurationMins": 300, "resetsAt": 1_795_662_000.5}}));
        assert!(rate_limits(&weekly_only).unwrap().get("primary").is_none());
        assert!(rate_limits(&json!({"five_hour": {"utilization": "high"}})).is_err());
        assert!(rate_limits(&json!({})).is_err());
    }
}
