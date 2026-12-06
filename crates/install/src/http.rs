//! HTTPS reads of release channels, and a download streamed to a file with
//! its digest computed as it is written.

use std::path::Path;
use std::time::{Duration, Instant};

use futures_util::StreamExt;
use sha2::Digest as _;
use tokio::io::AsyncWriteExt;

/// What a download is checked against: the digest its channel publishes.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) enum Digest {
    Sha256([u8; 32]),
    Sha512([u8; 64]),
}

/// No release is larger than this; a download that grows past it is refused.
const MAX_DOWNLOAD: u64 = 4 << 30;
/// Channel metadata is small.
const MAX_METADATA: usize = 4 << 20;
/// How often progress is reported, at most.
const PROGRESS_EVERY: Duration = Duration::from_millis(200);

pub(crate) struct Http {
    client: reqwest::Client,
}

impl Http {
    pub fn new() -> Result<Http, String> {
        let builder = reqwest::Client::builder()
            .user_agent("chirality-engine")
            .connect_timeout(Duration::from_secs(20))
            .read_timeout(Duration::from_secs(60))
            // Tests read from a loopback server; everything else is HTTPS, redirects included.
            .https_only(!cfg!(any(test, feature = "testkit")));
        #[cfg(not(windows))]
        let builder = builder.tls_backend_preconfigured(tls()?);
        let client = builder.build().map_err(|_| "The download could not be prepared.".to_string())?;
        Ok(Http { client })
    }

    async fn get(&self, url: &str) -> Result<reqwest::Response, String> {
        let response = self.client.get(url).send().await.map_err(|_| "The release channel could not be reached.".to_string())?;
        if !response.status().is_success() {
            return Err(format!("The release channel answered {}.", response.status().as_u16()));
        }
        Ok(response)
    }

    /// A small body, as text.
    pub async fn text(&self, url: &str) -> Result<String, String> {
        let mut response = self.get(url).await?;
        let mut body = Vec::new();
        while let Some(chunk) = response.chunk().await.map_err(|_| "The release channel could not be read.".to_string())? {
            body.extend_from_slice(&chunk);
            if body.len() > MAX_METADATA {
                return Err("The release channel's answer is too large.".into());
            }
        }
        String::from_utf8(body).map_err(|_| "The release channel's answer could not be read.".into())
    }

    /// A small body, as JSON.
    pub async fn json<T: serde::de::DeserializeOwned>(&self, url: &str) -> Result<T, String> {
        serde_json::from_str(&self.text(url).await?).map_err(|_| "The release channel's answer could not be read.".into())
    }

    /// Downloads `url` into `dest`, reporting bytes as they arrive, and checks
    /// what was written against `digest` (and `size`, when the channel gives it).
    pub async fn download(&self, url: &str, dest: &Path, digest: &Digest, size: Option<u64>, progress: &mut (dyn FnMut(u64, Option<u64>) + Send)) -> Result<(), String> {
        let response = self.get(url).await?;
        let total = size.or(response.content_length());
        let failed = |_| "The download could not be saved.".to_string();
        let mut file = tokio::fs::File::create(dest).await.map_err(failed)?;
        let (mut sha256, mut sha512) = (sha2::Sha256::new(), sha2::Sha512::new());
        let (mut bytes, mut reported) = (0u64, Instant::now());
        progress(0, total);
        let mut stream = response.bytes_stream();
        while let Some(chunk) = stream.next().await {
            let chunk = chunk.map_err(|_| "The download was interrupted.".to_string())?;
            bytes += chunk.len() as u64;
            if bytes > MAX_DOWNLOAD || total.is_some_and(|total| bytes > total) {
                return Err("The download is larger than its release.".into());
            }
            match digest {
                Digest::Sha256(_) => sha256.update(&chunk),
                Digest::Sha512(_) => sha512.update(&chunk),
            }
            file.write_all(&chunk).await.map_err(failed)?;
            if reported.elapsed() >= PROGRESS_EVERY {
                progress(bytes, total);
                reported = Instant::now();
            }
        }
        file.sync_all().await.map_err(failed)?;
        progress(bytes, total);
        if size.is_some_and(|size| size != bytes) {
            return Err("The download is incomplete.".into());
        }
        let matches = match digest {
            Digest::Sha256(want) => sha256.finalize().as_slice() == want,
            Digest::Sha512(want) => sha512.finalize().as_slice() == want,
        };
        if !matches {
            return Err("The download does not match its published checksum.".into());
        }
        Ok(())
    }
}

/// rustls with ring and the platform's certificate verifier, set on this client only.
/// ring, not aws-lc-rs: ring builds with a C compiler alone, without the CMake or NASM aws-lc-rs can need.
#[cfg(not(windows))]
#[allow(deprecated, reason = "rustls 0.23.48 deprecates its ring provider for lacking post-quantum key exchange; the engine keeps ring over aws-lc-rs for its build")]
fn tls() -> Result<rustls::ClientConfig, String> {
    use rustls_platform_verifier::BuilderVerifierExt;
    let provider = std::sync::Arc::new(rustls::crypto::ring::default_provider());
    let builder = rustls::ClientConfig::builder_with_provider(provider).with_safe_default_protocol_versions().map_err(|_| "The download could not be prepared.".to_string())?;
    Ok(builder.with_platform_verifier().map_err(|_| "The download could not be prepared.".to_string())?.with_no_client_auth())
}

/// Hex digits to bytes.
pub(crate) fn unhex<const N: usize>(text: &str) -> Option<[u8; N]> {
    let text = text.trim();
    if text.len() != N * 2 || !text.is_ascii() {
        return None;
    }
    let mut out = [0u8; N];
    for (i, byte) in out.iter_mut().enumerate() {
        *byte = u8::from_str_radix(&text[i * 2..i * 2 + 2], 16).ok()?;
    }
    Some(out)
}
