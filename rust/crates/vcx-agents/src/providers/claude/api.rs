//! Anthropic's API as the Claude login of a profile: its OAuth token from the keychain (or `.credentials.json`), and
//! curl for the HTTPS calls. The token goes to curl on stdin, never as an argument another process could read.

use serde_json::Value;
use sha2::{Digest, Sha256};
use std::path::Path;
use std::process::Stdio;
use std::time::Duration;
use tokio::io::AsyncWriteExt;
use tokio::process::{Child, Command};

const KEYCHAIN_TIMEOUT: Duration = Duration::from_secs(5);
const KEYCHAIN_SERVICE: &str = "Claude Code-credentials";

/// The keychain item of a Claude profile: the default one has none, another home a hash of its path.
pub fn keychain_service(home: Option<&Path>) -> String {
    match home {
        None => KEYCHAIN_SERVICE.into(),
        Some(home) => {
            let digest = Sha256::digest(home.to_string_lossy().as_bytes());
            let hex: String = digest.iter().map(|byte| format!("{byte:02x}")).collect();
            format!("{KEYCHAIN_SERVICE}-{}", &hex[..8])
        }
    }
}

/// `home` is the profile's `CLAUDE_CONFIG_DIR`, `None` for `~/.claude`.
pub async fn access_token(home: Option<&Path>, default: &Path) -> Option<String> {
    let mut security = Command::new("/usr/bin/security");
    security.args(["find-generic-password", "-s", &keychain_service(home), "-w"]).stdin(Stdio::null()).stderr(Stdio::null()).kill_on_drop(true);
    let stored = match tokio::time::timeout(KEYCHAIN_TIMEOUT, security.output()).await {
        Ok(Ok(output)) if output.status.success() => output.stdout,
        _ => Vec::new(),
    };
    let data = if stored.is_empty() { std::fs::read(home.unwrap_or(default).join(".credentials.json")).unwrap_or_default() } else { stored };
    let credentials: Value = serde_json::from_slice(&data).ok()?;
    credentials.pointer("/claudeAiOauth/accessToken").and_then(Value::as_str).filter(|token| !token.is_empty()).map(str::to_owned)
}

/// A running GET of `url`, its answer on stdout.
pub async fn get(token: &str, arguments: &[&str], url: &str) -> std::io::Result<Child> {
    let mut curl = Command::new("/usr/bin/curl");
    curl.args(["-sS", "-H", "@-", "-H", "anthropic-beta: oauth-2025-04-20", "-A", concat!("VibeCodeX/", env!("CARGO_PKG_VERSION"))]).args(arguments).arg(url)
        .stdin(Stdio::piped()).stdout(Stdio::piped()).stderr(Stdio::null()).kill_on_drop(true);
    let mut child = curl.spawn()?;
    if let Some(mut input) = child.stdin.take() {
        input.write_all(format!("Authorization: Bearer {token}\n").as_bytes()).await?;
    }
    Ok(child)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn names_the_keychain_item_of_a_profile_by_a_hash_of_its_home() {
        let other = keychain_service(Some(Path::new("/Users/user/.claude-work")));

        assert_eq!(keychain_service(None), "Claude Code-credentials");
        assert!(other.starts_with("Claude Code-credentials-") && other.len() == KEYCHAIN_SERVICE.len() + 9);
    }
}
