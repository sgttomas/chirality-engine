//! Each harness's official release channel (`docs/harnesses.md`, Release
//! channels): the newest release for this platform, where to download it,
//! and the digest its channel publishes for the download.

use std::collections::HashMap;

use serde::Deserialize;

use super::http::{Digest, Http, unhex};
use super::install::{numbers, target};
use crate::api::Harness;

/// Where each channel is read. Tests point them at a loopback server.
#[derive(Clone, Debug)]
pub struct Channels {
    /// GitHub's latest release of `openai/codex`.
    pub codex: String,
    /// The folder holding `stable`, `latest` and `<version>/manifest.json`.
    pub claude_code: String,
    /// The folder holding `<platform>.json`.
    pub antigravity: String,
}

impl Default for Channels {
    fn default() -> Self {
        Channels {
            codex: "https://api.github.com/repos/openai/codex/releases/latest".into(),
            claude_code: "https://storage.googleapis.com/claude-code-dist-86c565f3-f756-42ad-8dfa-d59b1c096819/claude-code-releases".into(),
            antigravity: "https://antigravity-cli-auto-updater-974169037036.us-central1.run.app/manifests".into(),
        }
    }
}

/// How a download becomes a release folder.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) enum Package {
    /// Codex's `.tar.gz`: `bin/codex` and `codex-path/`.
    CodexArchive,
    /// Antigravity's `.tar.gz`, whose `antigravity` is installed as `agy`.
    AgyArchive,
    /// The executable itself, saved under this name.
    Executable(String),
}

/// A release to install.
#[derive(Clone, Debug)]
pub(crate) struct Release {
    pub version: String,
    pub url: String,
    pub digest: Digest,
    pub size: Option<u64>,
    pub package: Package,
}

impl Release {
    /// The executable's path in the release folder.
    pub fn executable(&self) -> String {
        match &self.package {
            Package::CodexArchive => if cfg!(windows) { "bin/codex.exe" } else { "bin/codex" }.into(),
            Package::AgyArchive => "agy".into(),
            Package::Executable(name) => name.clone(),
        }
    }
}

#[derive(Deserialize)]
struct GithubRelease {
    tag_name: String,
    assets: Vec<GithubAsset>,
}

#[derive(Deserialize)]
struct GithubAsset {
    name: String,
    browser_download_url: String,
    digest: Option<String>,
    size: Option<u64>,
}

#[derive(Deserialize)]
struct ClaudeManifest {
    version: String,
    platforms: HashMap<String, ClaudePlatform>,
}

#[derive(Deserialize)]
struct ClaudePlatform {
    binary: Option<String>,
    checksum: String,
    size: Option<u64>,
}

#[derive(Deserialize)]
struct AgyManifest {
    version: String,
    url: String,
    sha512: String,
}

/// A version the engine can name a folder after: `major.minor.patch`.
fn version(text: &str) -> Result<String, String> {
    let text = text.trim();
    numbers(text).map(|_| text.to_string()).ok_or_else(|| "The release channel names no version.".into())
}

/// The newest release of `harness` for this platform.
pub(crate) async fn latest(http: &Http, channels: &Channels, harness: Harness) -> Result<Release, String> {
    let platform = target(harness).ok_or("This platform is not supported.")?;
    let unpublished = || "The release channel has no release for this platform.".to_string();
    let no_checksum = || "The release channel publishes no checksum for this release.".to_string();
    match harness {
        Harness::Codex => {
            let release: GithubRelease = http.json(&channels.codex).await?;
            let version = version(release.tag_name.strip_prefix("rust-v").ok_or_else(unpublished)?)?;
            let name = format!("codex-package-{platform}.tar.gz");
            let asset = release.assets.into_iter().find(|a| a.name == name).ok_or_else(unpublished)?;
            let digest = asset.digest.as_deref().and_then(|d| d.strip_prefix("sha256:")).and_then(unhex::<32>).ok_or_else(no_checksum)?;
            Ok(Release { version, url: asset.browser_download_url, digest: Digest::Sha256(digest), size: asset.size, package: Package::CodexArchive })
        }
        Harness::ClaudeCode => {
            let base = channels.claude_code.trim_end_matches('/');
            let stable = version(&http.text(&format!("{base}/stable")).await?)?;
            let selected = if crate::versions::below_minimum(harness, &stable).is_some() {
                version(&http.text(&format!("{base}/latest")).await?)?
            } else {
                stable
            };
            let manifest: ClaudeManifest = http.json(&format!("{base}/{selected}/manifest.json")).await?;
            if version(&manifest.version)? != selected {
                return Err("The release channel's manifest names another version.".into());
            }
            let entry = manifest.platforms.get(platform).ok_or_else(unpublished)?;
            let binary = entry.binary.clone().unwrap_or_else(|| if cfg!(windows) { "claude.exe" } else { "claude" }.into());
            if !matches!(binary.as_str(), "claude" | "claude.exe") {
                return Err("The release channel names an unexpected file.".into());
            }
            let digest = unhex::<32>(&entry.checksum).ok_or_else(no_checksum)?;
            let url = format!("{base}/{selected}/{platform}/{binary}");
            Ok(Release { version: selected, url, digest: Digest::Sha256(digest), size: entry.size, package: Package::Executable(binary) })
        }
        Harness::Antigravity => {
            let base = channels.antigravity.trim_end_matches('/');
            let manifest: AgyManifest = http.json(&format!("{base}/{platform}.json")).await?;
            let digest = unhex::<64>(&manifest.sha512).ok_or_else(no_checksum)?;
            let path = manifest.url.split(['?', '#']).next().unwrap_or_default().to_ascii_lowercase();
            let package = if path.ends_with(".tar.gz") && !cfg!(windows) {
                Package::AgyArchive
            } else if path.ends_with(".exe") && cfg!(windows) {
                Package::Executable("agy.exe".into())
            } else {
                return Err("The release channel offers a format the engine does not install.".into());
            };
            Ok(Release { version: version(&manifest.version)?, url: manifest.url, digest: Digest::Sha512(digest), size: None, package })
        }
    }
}
