//! Driving the `morse` CLI and understanding what it printed.
//!
//! `morse entry add` writes a file to Walrus and registers the entry on Sui.
//! With the global `--json` flag it prints one JSON object; without it, humans
//! get ANSI-coloured prose. Both shapes are parsed here, because a CLI upgrade
//! must not take the proof pipeline down.

#[cfg(windows)]
use std::path::Path;
use std::sync::OnceLock;
use std::time::Duration;

use async_trait::async_trait;
use regex::Regex;
use serde::{Deserialize, Serialize};
use tokio::time::timeout;

/// Regex that matches the ANSI SGR/cursor sequences Morse prints when it thinks
/// it is talking to a terminal.
fn ansi_regex() -> &'static Regex {
    static RE: OnceLock<Regex> = OnceLock::new();
    RE.get_or_init(|| {
        Regex::new(r"\x1B(?:[@-Z\\-_]|\[[0-?]*[ -/]*[@-~])").expect("valid ansi regex")
    })
}

fn safe_slug_regex() -> &'static Regex {
    static RE: OnceLock<Regex> = OnceLock::new();
    RE.get_or_init(|| Regex::new(r"^[a-zA-Z0-9][a-zA-Z0-9._-]{0,127}$").expect("valid slug regex"))
}

/// Removes the ANSI colour/cursor sequences from a CLI string.
pub fn strip_ansi(input: &str) -> String {
    ansi_regex().replace_all(input, "").into_owned()
}

/// Rejects anything that is not `^[a-zA-Z0-9][a-zA-Z0-9._-]{0,127}$`.
///
/// Slugs and collection names end up in argv and in a file path, so they are
/// validated rather than trusted: `../etc/passwd` must never reach the child
/// process.
pub fn validate_slug(value: &str, label: &str) -> Result<(), String> {
    if !safe_slug_regex().is_match(value) {
        return Err(format!(
            "Invalid {label}: must match ^[a-zA-Z0-9][a-zA-Z0-9._-]{{0,127}}$"
        ));
    }
    Ok(())
}

/// What a successful `morse entry add` produced.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct MorseOutput {
    /// Zero-based entry index inside the collection (Morse prints it as a number).
    pub entry_id: String,
    /// Sui transaction digest, when the CLI reports one.
    pub sui_tx_digest: Option<String>,
    /// Walrus blob ID that holds the payload bytes.
    pub walrus_blob_id: String,
    /// Aggregator URL where the blob can be read back.
    pub walrus_view_url: String,
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
struct MorseJsonOutput {
    #[serde(alias = "entry_id", alias = "id")]
    entry_id: Option<serde_json::Value>,
    #[serde(alias = "sui_tx_digest", alias = "txDigest", alias = "digest")]
    sui_tx_digest: Option<String>,
    #[serde(alias = "walrus_blob_id", alias = "blobId", alias = "blob_id")]
    walrus_blob_id: Option<String>,
    #[serde(alias = "walrus_view_url", alias = "viewUrl")]
    walrus_view_url: Option<String>,
}

fn json_value_to_id(v: Option<serde_json::Value>) -> Option<String> {
    match v? {
        serde_json::Value::String(s) if !s.trim().is_empty() => Some(s.trim().to_string()),
        serde_json::Value::Number(n) => Some(n.to_string()),
        _ => None,
    }
}

/// Parses both shapes the CLI can emit: the `--json` object and the
/// human-readable "Added entry #4 … (tx: …)" prose.
///
/// The prose path exists because a future CLI release may change the JSON, and
/// a proof pipeline that silently stops recording proofs is worse than a
/// brittle regex.
pub fn parse_morse_stdout(raw_stdout: &str) -> Result<MorseOutput, String> {
    let clean = strip_ansi(raw_stdout).trim().to_string();
    if clean.is_empty() {
        return Err("Morse CLI returned empty stdout".to_string());
    }

    let json_candidate = if clean.starts_with('{') {
        Some(clean.as_str())
    } else {
        clean
            .lines()
            .rev()
            .map(str::trim)
            .find(|l| l.starts_with('{') && l.ends_with('}'))
    };

    if let Some(raw_json) = json_candidate {
        if let Ok(parsed) = serde_json::from_str::<MorseJsonOutput>(raw_json) {
            if let (Some(entry_id), Some(walrus_blob_id)) = (
                json_value_to_id(parsed.entry_id),
                parsed
                    .walrus_blob_id
                    .clone()
                    .filter(|s| !s.trim().is_empty()),
            ) {
                let walrus_view_url = parsed
                    .walrus_view_url
                    .clone()
                    .filter(|s| !s.trim().is_empty())
                    .unwrap_or_else(|| {
                        format!(
                            "https://aggregator.walrus-testnet.walrus.space/v1/blobs/{walrus_blob_id}"
                        )
                    });
                return Ok(MorseOutput {
                    entry_id,
                    sui_tx_digest: parsed.sui_tx_digest.filter(|s| !s.trim().is_empty()),
                    walrus_blob_id,
                    walrus_view_url,
                });
            }
        }
    }

    let extract = |patterns: &[&str]| -> Option<String> {
        for pat in patterns {
            if let Ok(re) = Regex::new(pat) {
                if let Some(m) = re.captures(&clean).and_then(|caps| caps.get(1)) {
                    let val = m.as_str().trim();
                    if !val.is_empty() {
                        return Some(val.to_string());
                    }
                }
            }
        }
        None
    };

    let entry_id = extract(&[
        r"(?i)(?:entryId|entry_id|Entry\s*ID)\s*[:=]\s*([^\s,\n]+)",
        r"(?i)\bentry\s+#(\d+)\b",
        r"(?i)\bentry\s+([a-zA-Z0-9_-]{6,})",
    ]);
    let sui_tx_digest = extract(&[
        r"(?i)(?:suiTxDigest|sui_tx_digest|Sui\s*Tx(?:\s*Digest)?|txDigest|Digest)\s*[:=]\s*([^\s,\n]+)",
        r"(?i)\(\s*tx\s*:\s*([^)\s]+)\s*\)",
    ]);
    let mut walrus_view_url = extract(&[
        r"(?i)(?:walrusViewUrl|walrus_view_url|View\s*URL|Walrus\s*URL|view)\s*[:=]\s*(https?://[^\s,\n]+)",
        r"(https?://[^\s]*walrus[^\s]*/v1/blobs/[^\s,\n]+)",
        r"(https?://[^\s]*walrus[^\s]*/blobs/[^\s,\n]+)",
    ]);
    let walrus_blob_id = extract(&[
        r"(?i)(?:walrusBlobId|walrus_blob_id|Walrus\s*Blob\s*ID|blobId|Blob\s*ID)\s*[:=]\s*([^\s,\n]+)",
    ])
    .or_else(|| {
        walrus_view_url
            .as_deref()
            .and_then(|u| u.rsplit("/blobs/").next())
            .map(|s| s.split(['?', '#', '/']).next().unwrap_or("").trim().to_string())
            .filter(|s| !s.is_empty())
    });

    match (entry_id, walrus_blob_id) {
        (Some(eid), Some(bid)) => {
            if walrus_view_url.is_none() {
                walrus_view_url = Some(format!(
                    "https://aggregator.walrus-testnet.walrus.space/v1/blobs/{bid}"
                ));
            }
            Ok(MorseOutput {
                entry_id: eid,
                sui_tx_digest,
                walrus_blob_id: bid,
                walrus_view_url: walrus_view_url.unwrap_or_default(),
            })
        }
        _ => Err(format!("Failed to parse Morse CLI output: {clean}")),
    }
}

/// The seam that lets you test the pipeline without the real CLI.
///
/// Production uses [`CliMorseRunner`]; tests implement this with a canned
/// string, so the SHA-256, the queue and the retries are all exercised offline.
#[async_trait]
pub trait MorseRunner: Send + Sync {
    /// Run `morse …` with the given arguments and return its stdout.
    async fn run_entry_add(
        &self,
        args: Vec<String>,
        timeout_dur: Duration,
    ) -> Result<String, String>;
}

/// Runs the installed `morse` CLI as a child process.
///
/// Resolution order: `MORSE_BIN` (a full path to any executable), then on
/// Windows the global npm shim `@arcadiasystems/morse-cli/dist/index.js` via
/// `node`, then `morse` from `PATH`.
#[derive(Debug, Default, Clone, Copy)]
pub struct CliMorseRunner;

fn build_morse_command(args: &[String]) -> tokio::process::Command {
    if let Ok(bin) = std::env::var("MORSE_BIN") {
        if !bin.trim().is_empty() {
            let mut cmd = tokio::process::Command::new(bin.trim());
            cmd.args(args);
            return cmd;
        }
    }

    #[cfg(windows)]
    {
        if let Ok(appdata) = std::env::var("APPDATA") {
            let entry_js = Path::new(&appdata)
                .join("npm")
                .join("node_modules")
                .join("@arcadiasystems")
                .join("morse-cli")
                .join("dist")
                .join("index.js");
            if entry_js.exists() {
                let mut cmd = tokio::process::Command::new("node");
                cmd.arg(entry_js).args(args);
                return cmd;
            }
        }
        let mut cmd = tokio::process::Command::new("cmd");
        cmd.args(["/C", "morse"]).args(args);
        cmd
    }

    #[cfg(not(windows))]
    {
        let mut cmd = tokio::process::Command::new("morse");
        cmd.args(args);
        cmd
    }
}

#[async_trait]
impl MorseRunner for CliMorseRunner {
    async fn run_entry_add(
        &self,
        args: Vec<String>,
        timeout_dur: Duration,
    ) -> Result<String, String> {
        let fut = build_morse_command(&args).output();
        let output = timeout(timeout_dur, fut)
            .await
            .map_err(|_| "Morse CLI timed out".to_string())?
            .map_err(|e| format!("Failed to spawn morse CLI: {e}"))?;

        let stdout = String::from_utf8_lossy(&output.stdout).into_owned();
        if !output.status.success() {
            let stderr = strip_ansi(&String::from_utf8_lossy(&output.stderr));
            let err_out = if stderr.trim().is_empty() {
                strip_ansi(&stdout)
            } else {
                stderr
            };
            return Err(format!(
                "Morse CLI exited with {}: {}",
                output.status,
                err_out.trim()
            ));
        }
        Ok(stdout)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_ansi_text_and_rejects_bad_slug() {
        let raw = "\x1b[32mentryId=0xabc123\x1b[0m\nwalrusBlobId=blob_987654321\n";
        let out = parse_morse_stdout(raw).expect("parse text stdout");
        assert_eq!(out.entry_id, "0xabc123");
        assert_eq!(out.walrus_blob_id, "blob_987654321");
        assert!(validate_slug("btc-150k-2026", "slug").is_ok());
        assert!(validate_slug("../etc/passwd", "slug").is_err());
        assert!(validate_slug("", "slug").is_err());
    }

    #[test]
    fn parses_real_morse_cli_json_and_human_formats() {
        let real_json = r#"{"network":"testnet","digest":"7xRealSuiDigest999","gasUsedMist":"1200000","entryId":0,"revisionId":0,"blobObjectId":"0xobj1","blobId":"0iKeiiRealWalrusBlob123","viewUrl":"https://aggregator.walrus-testnet.walrus.space/v1/blobs/0iKeiiRealWalrusBlob123"}"#;
        let out = parse_morse_stdout(real_json).expect("parse real cli json");
        assert_eq!(out.entry_id, "0");
        assert_eq!(out.sui_tx_digest.as_deref(), Some("7xRealSuiDigest999"));
        assert_eq!(out.walrus_blob_id, "0iKeiiRealWalrusBlob123");

        let real_human = "Added entry #4 \"demo-bet-1\". (tx: D9YfjkRealDigest)\n  view: https://aggregator.walrus-testnet.walrus.space/v1/blobs/BlobFromUrl999";
        let out2 = parse_morse_stdout(real_human).expect("parse real cli text");
        assert_eq!(out2.entry_id, "4");
        assert_eq!(out2.sui_tx_digest.as_deref(), Some("D9YfjkRealDigest"));
        assert_eq!(out2.walrus_blob_id, "BlobFromUrl999");
    }

    #[test]
    fn empty_stdout_is_an_error_not_a_silent_pass() {
        assert!(parse_morse_stdout("   \n\x1b[0m").is_err());
        assert!(parse_morse_stdout("Uploading 65 bytes to Walrus...").is_err());
    }
}
