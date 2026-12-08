//! Reading a proof back and checking it, which is the whole point.
//!
//! The verifier does not trust the operator's database, the frontend, or even
//! this backend. It downloads the blob from a Walrus aggregator, hashes the raw
//! bytes, and compares the digest with the one anchored on Arc.

use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};

/// The public Walrus Testnet aggregator.
pub const TESTNET_AGGREGATOR: &str = "https://aggregator.walrus-testnet.walrus.space/v1/blobs";

/// `0x`-prefixed SHA-256 of the given bytes — the exact value
/// `PulsWalrusRegistry.anchorProof` expects.
pub fn sha256_hex(bytes: &[u8]) -> String {
    let mut hasher = Sha256::new();
    hasher.update(bytes);
    format!("0x{}", hex::encode(hasher.finalize()))
}

/// Result of a full "Walrus == Arc" check.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct VerifyReport {
    /// Blob that was read.
    pub walrus_blob_id: String,
    /// URL the bytes came from.
    pub source_url: String,
    /// Digest recomputed from the downloaded bytes.
    pub computed_sha256: String,
    /// Digest anchored on Arc.
    pub anchored_sha256: String,
    /// Size of the downloaded payload.
    pub bytes_length: usize,
    /// `true` when both digests match — the proof is authentic.
    pub matches: bool,
}

impl VerifyReport {
    /// Returns the parsed JSON payload when the digests match, so an explorer UI
    /// can render the receipt only after it has been proven.
    pub fn verified_payload(&self, raw: &[u8]) -> Option<serde_json::Value> {
        if !self.matches {
            return None;
        }
        serde_json::from_slice(raw).ok()
    }
}

/// Minimal Walrus aggregator client.
#[derive(Debug, Clone)]
pub struct WalrusClient {
    base: String,
    http: http_reqwest::Client,
}

impl WalrusClient {
    /// Points the client at any aggregator (testnet by default).
    pub fn new(base: impl Into<String>) -> Self {
        Self {
            base: base.into().trim_end_matches('/').to_string(),
            http: http_reqwest::Client::builder()
                .timeout(std::time::Duration::from_secs(30))
                .build()
                .unwrap_or_default(),
        }
    }

    /// Uses the canonical Walrus Testnet aggregator.
    pub fn testnet() -> Self {
        Self::new(TESTNET_AGGREGATOR)
    }

    /// The aggregator URL for a blob.
    pub fn view_url(&self, blob_id: &str) -> String {
        format!("{}/{}", self.base, blob_id.trim())
    }

    /// Downloads the raw bytes of a blob.
    pub async fn fetch_blob(&self, blob_id: &str) -> Result<Vec<u8>, String> {
        let url = self.view_url(blob_id);
        let response = self
            .http
            .get(&url)
            .send()
            .await
            .map_err(|e| format!("Walrus aggregator unreachable: {e}"))?;

        let status = response.status();
        if !status.is_success() {
            return Err(format!("Walrus aggregator returned {status} for {url}"));
        }

        response
            .bytes()
            .await
            .map(|b| b.to_vec())
            .map_err(|e| format!("Failed to read Walrus blob bytes: {e}"))
    }

    /// Fetches a blob, re-hashes it and compares against the on-chain digest.
    ///
    /// This is the server half of a "Verify Proof (Walrus == Arc)" button: the
    /// browser can do the same thing with `crypto.subtle.digest`, and the
    /// endpoint exists so it also works when the aggregator blocks CORS.
    pub async fn verify(
        &self,
        blob_id: &str,
        anchored_sha256: &str,
    ) -> Result<VerifyReport, String> {
        let bytes = self.fetch_blob(blob_id).await?;
        let computed = sha256_hex(&bytes);
        let anchored = anchored_sha256.trim().to_ascii_lowercase();
        let computed_cmp = computed.to_ascii_lowercase();
        Ok(VerifyReport {
            walrus_blob_id: blob_id.to_string(),
            source_url: self.view_url(blob_id),
            computed_sha256: computed,
            anchored_sha256: anchored_sha256.to_string(),
            bytes_length: bytes.len(),
            matches: computed_cmp == anchored,
        })
    }

    /// Fetches a blob and returns it only if it verifies.
    pub async fn fetch_verified(
        &self,
        blob_id: &str,
        anchored_sha256: &str,
    ) -> Result<(VerifyReport, serde_json::Value), String> {
        let bytes = self.fetch_blob(blob_id).await?;
        let report = {
            let computed = sha256_hex(&bytes);
            VerifyReport {
                walrus_blob_id: blob_id.to_string(),
                source_url: self.view_url(blob_id),
                computed_sha256: computed.clone(),
                anchored_sha256: anchored_sha256.to_string(),
                bytes_length: bytes.len(),
                matches: computed.eq_ignore_ascii_case(anchored_sha256.trim()),
            }
        };
        if !report.matches {
            return Err(format!(
                "proof mismatch: walrus={} arc={}",
                report.computed_sha256, report.anchored_sha256
            ));
        }
        let payload = serde_json::from_slice(&bytes)
            .map_err(|e| format!("verified blob is not valid JSON: {e}"))?;
        Ok((report, payload))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn sha256_hex_is_stable_and_prefixed() {
        // sha256("") well-known test vector.
        assert_eq!(
            sha256_hex(b""),
            "0xe3b0c44298fc1c149afbf4c8996fb92427ae41e4649b934ca495991b7852b855"
        );
        assert_eq!(sha256_hex(b"").len(), 66);
    }

    #[test]
    fn reports_only_render_payload_on_match() {
        let report = VerifyReport {
            walrus_blob_id: "b".into(),
            source_url: "u".into(),
            computed_sha256: "0xaa".into(),
            anchored_sha256: "0xaa".into(),
            bytes_length: 2,
            matches: true,
        };
        assert!(report.verified_payload(br#"{"ok":true}"#).is_some());

        let bad = VerifyReport {
            matches: false,
            ..report
        };
        assert!(bad.verified_payload(br#"{"ok":true}"#).is_none());
    }
}
