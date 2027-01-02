//! Verified, user-consented GitHub Releases self-updater for Chromix.
//!
//! Security invariants:
//! - Only queries the official Chromix GitHub Releases endpoint over HTTPS
//!   using the OS native TLS store (Windows Schannel via `native-tls`).
//! - Only downloads release assets matching the official release prefix.
//! - Fails closed if `SHA256SUMS.txt` is missing, malformed, or does not match
//!   the downloaded `chromix.exe` SHA-256 digest byte-for-byte.
//! - Enforces a maximum download size (`MAX_BINARY_BYTES`) and always cleans
//!   up temporary files via RAII drop guard.
//! - Never restarts automatically; the UI prompts the user explicitly.

use std::fmt::Write as _;
use std::fs::{self, File};
use std::io::{BufWriter, Read, Write};
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

use anyhow::{Context, bail};
use semver::Version;
use serde::Deserialize;
use sha2::{Digest, Sha256};

pub const CURRENT_VERSION: &str = env!("CARGO_PKG_VERSION");

const RELEASES_LATEST_URL: &str =
    "https://api.github.com/repos/aymn-12/Chromix/releases/latest";
const ALLOWED_DOWNLOAD_PREFIX: &str =
    "https://github.com/aymn-12/Chromix/releases/download/";
const BINARY_ASSET_NAME: &str = "chromix.exe";
const CHECKSUMS_ASSET_NAME: &str = "SHA256SUMS.txt";
const MAX_BINARY_BYTES: u64 = 100 * 1024 * 1024;
const MAX_CHECKSUMS_BYTES: u64 = 64 * 1024;
const MAX_NOTES_CHARS: usize = 1200;
const CHUNK_SIZE: usize = 32 * 1024;
const PROGRESS_INTERVAL: Duration = Duration::from_millis(60);

#[derive(Debug, Clone)]
pub struct ReleaseInfo {
    pub version: String,
    #[allow(dead_code)]
    pub tag: String,
    pub notes: String,
    pub binary_url: String,
    pub checksums_url: String,
    pub binary_size: u64,
}

#[derive(Debug, Clone)]
pub enum CheckOutcome {
    UpToDate,
    Available(ReleaseInfo),
}

#[derive(Debug, Clone)]
pub enum DownloadStage {
    Downloading { downloaded: u64, total: u64 },
    Verifying,
    Replacing,
}

#[derive(Debug, Deserialize)]
struct GithubRelease {
    tag_name: String,
    #[serde(default)]
    draft: bool,
    #[serde(default)]
    prerelease: bool,
    #[serde(default)]
    body: Option<String>,
    #[serde(default)]
    assets: Vec<GithubAsset>,
}

#[derive(Debug, Deserialize)]
struct GithubAsset {
    name: String,
    browser_download_url: String,
    #[serde(default)]
    size: u64,
}

struct TempFileGuard(PathBuf);

impl TempFileGuard {
    fn path(&self) -> &Path {
        &self.0
    }
}

impl Drop for TempFileGuard {
    fn drop(&mut self) {
        let _ = fs::remove_file(&self.0);
    }
}

fn user_agent() -> String {
    format!("Chromix/{CURRENT_VERSION}")
}

fn build_agent(timeout_secs: u64) -> ureq::Agent {
    let tls = ureq::tls::TlsConfig::builder()
        .provider(ureq::tls::TlsProvider::NativeTls)
        .build();
    let config = ureq::Agent::config_builder()
        .tls_config(tls)
        .timeout_global(Some(Duration::from_secs(timeout_secs)))
        .build();
    config.into()
}

fn parse_version(raw: &str) -> anyhow::Result<Version> {
    let trimmed = raw.trim();
    let stripped = trimmed
        .strip_prefix('v')
        .or_else(|| trimmed.strip_prefix('V'))
        .unwrap_or(trimmed);
    Version::parse(stripped).with_context(|| format!("Invalid version string: {raw:?}"))
}

/// Returns `true` when `candidate_tag` is a stable release strictly newer than `current`.
pub fn is_newer_version(current: &str, candidate_tag: &str) -> anyhow::Result<bool> {
    let cur = parse_version(current)?;
    let cand = parse_version(candidate_tag)?;
    if !cand.pre.is_empty() {
        return Ok(false);
    }
    Ok(cand > cur)
}

pub fn validate_release_url(url: &str) -> anyhow::Result<()> {
    if !url.starts_with(ALLOWED_DOWNLOAD_PREFIX) {
        bail!("Rejected unexpected download URL: {url}");
    }
    Ok(())
}

pub fn format_release_notes(raw: Option<&str>) -> String {
    let normalized = raw
        .unwrap_or_default()
        .replace("\r\n", "\n")
        .replace('\r', "\n");
    let trimmed = normalized.trim();
    if trimmed.is_empty() {
        return "No release notes provided for this version.".to_string();
    }
    if trimmed.chars().count() <= MAX_NOTES_CHARS {
        return trimmed.to_string();
    }
    let truncated: String = trimmed.chars().take(MAX_NOTES_CHARS).collect();
    format!("{}…", truncated.trim_end())
}

/// Parses a `SHA256SUMS.txt` file and returns the lowercase 64-hex SHA-256 for `asset_name`.
pub fn parse_sha256_for_asset(sums_text: &str, asset_name: &str) -> anyhow::Result<String> {
    let content = sums_text.strip_prefix('\u{feff}').unwrap_or(sums_text);
    for line in content.lines() {
        let line = line.trim();
        if line.is_empty() || line.starts_with('#') {
            continue;
        }
        let mut parts = line.split_whitespace();
        let Some(hash_raw) = parts.next() else {
            continue;
        };
        let Some(file_raw) = parts.next() else {
            continue;
        };
        let file_name = file_raw.strip_prefix('*').unwrap_or(file_raw);
        if !file_name.eq_ignore_ascii_case(asset_name) {
            continue;
        }
        if hash_raw.len() != 64 || !hash_raw.bytes().all(|b| b.is_ascii_hexdigit()) {
            bail!("Malformed SHA-256 checksum for {asset_name}");
        }
        return Ok(hash_raw.to_ascii_lowercase());
    }
    bail!("Missing SHA-256 entry for {asset_name} in {CHECKSUMS_ASSET_NAME}")
}

fn encode_hex_lower(bytes: &[u8]) -> String {
    let mut out = String::with_capacity(bytes.len() * 2);
    for b in bytes {
        let _ = write!(&mut out, "{b:02x}");
    }
    out
}

/// Streams `reader` into `writer`, computes SHA-256, enforces `max_bytes`,
/// and verifies the digest matches `expected_hex`.
fn hash_reader_verified<R, W, F>(
    reader: &mut R,
    writer: &mut W,
    expected_hex: &str,
    total_hint: u64,
    max_bytes: u64,
    mut on_progress: F,
) -> anyhow::Result<()>
where
    R: Read,
    W: Write,
    F: FnMut(u64, u64),
{
    let mut hasher = Sha256::new();
    let mut buf = [0u8; CHUNK_SIZE];
    let mut downloaded: u64 = 0;
    let mut last_report = Instant::now();

    loop {
        let read = reader.read(&mut buf).context("Failed while reading update stream")?;
        if read == 0 {
            break;
        }
        downloaded = downloaded
            .checked_add(read as u64)
            .context("Update size overflow")?;
        if downloaded > max_bytes {
            bail!(
                "Update exceeds maximum allowed size ({} MiB)",
                max_bytes / (1024 * 1024)
            );
        }
        writer
            .write_all(&buf[..read])
            .context("Failed while writing update file")?;
        hasher.update(&buf[..read]);

        if last_report.elapsed() >= PROGRESS_INTERVAL {
            on_progress(downloaded, total_hint.max(downloaded));
            last_report = Instant::now();
        }
    }

    on_progress(downloaded, total_hint.max(downloaded));
    writer.flush().context("Failed to flush update file")?;

    let actual_hex = encode_hex_lower(&hasher.finalize());
    if !actual_hex.eq_ignore_ascii_case(expected_hex) {
        bail!("SHA-256 verification failed: expected {expected_hex}, got {actual_hex}");
    }
    Ok(())
}

pub fn check_latest_release() -> anyhow::Result<CheckOutcome> {
    let agent = build_agent(15);
    let mut response = agent
        .get(RELEASES_LATEST_URL)
        .header("User-Agent", &user_agent())
        .header("Accept", "application/vnd.github+json")
        .call()
        .context("Could not reach GitHub Releases")?;

    let rel: GithubRelease = response
        .body_mut()
        .read_json()
        .context("Could not parse GitHub Releases response")?;

    if rel.draft || rel.prerelease {
        return Ok(CheckOutcome::UpToDate);
    }

    if !is_newer_version(CURRENT_VERSION, &rel.tag_name)? {
        return Ok(CheckOutcome::UpToDate);
    }

    let binary_asset = rel
        .assets
        .iter()
        .find(|a| a.name.eq_ignore_ascii_case(BINARY_ASSET_NAME))
        .with_context(|| {
            format!(
                "Release {} does not include {BINARY_ASSET_NAME}",
                rel.tag_name
            )
        })?;

    let checksums_asset = rel
        .assets
        .iter()
        .find(|a| a.name.eq_ignore_ascii_case(CHECKSUMS_ASSET_NAME))
        .with_context(|| {
            format!(
                "Release {} does not include {CHECKSUMS_ASSET_NAME}; refusing unverified update",
                rel.tag_name
            )
        })?;

    validate_release_url(&binary_asset.browser_download_url)?;
    validate_release_url(&checksums_asset.browser_download_url)?;

    let version = parse_version(&rel.tag_name)?.to_string();

    Ok(CheckOutcome::Available(ReleaseInfo {
        version,
        tag: rel.tag_name,
        notes: format_release_notes(rel.body.as_deref()),
        binary_url: binary_asset.browser_download_url.clone(),
        checksums_url: checksums_asset.browser_download_url.clone(),
        binary_size: binary_asset.size,
    }))
}

pub fn download_and_install_update<F>(info: &ReleaseInfo, mut on_progress: F) -> anyhow::Result<()>
where
    F: FnMut(DownloadStage),
{
    validate_release_url(&info.checksums_url)?;
    validate_release_url(&info.binary_url)?;

    let sums_agent = build_agent(20);
    let mut sums_response = sums_agent
        .get(&info.checksums_url)
        .header("User-Agent", &user_agent())
        .call()
        .context("Failed to download SHA256SUMS.txt")?;

    let mut sums_bytes = Vec::new();
    sums_response
        .body_mut()
        .as_reader()
        .take(MAX_CHECKSUMS_BYTES + 1)
        .read_to_end(&mut sums_bytes)
        .context("Failed to read SHA256SUMS.txt")?;
    if sums_bytes.len() as u64 > MAX_CHECKSUMS_BYTES {
        bail!("{CHECKSUMS_ASSET_NAME} exceeds maximum allowed size");
    }
    let sums_text =
        String::from_utf8(sums_bytes).context("SHA256SUMS.txt is not valid UTF-8")?;
    let expected_hash = parse_sha256_for_asset(&sums_text, BINARY_ASSET_NAME)?;

    let now_millis = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_millis())
        .unwrap_or(0);
    let tmp_guard = TempFileGuard(
        std::env::temp_dir().join(format!("chromix-update-{}-{now_millis}.exe", std::process::id())),
    );

    let dl_agent = build_agent(180);
    let mut dl_response = dl_agent
        .get(&info.binary_url)
        .header("User-Agent", &user_agent())
        .call()
        .context("Failed to download updated chromix.exe")?;

    let total_hint = dl_response
        .body()
        .content_length()
        .unwrap_or(info.binary_size);
    if total_hint > MAX_BINARY_BYTES {
        bail!(
            "Update exceeds maximum allowed size ({} MiB)",
            MAX_BINARY_BYTES / (1024 * 1024)
        );
    }

    on_progress(DownloadStage::Downloading {
        downloaded: 0,
        total: total_hint,
    });

    {
        let file = File::create(tmp_guard.path()).context("Could not create temporary update file")?;
        let mut writer = BufWriter::new(file);
        let mut reader = dl_response.body_mut().as_reader();
        hash_reader_verified(
            &mut reader,
            &mut writer,
            &expected_hash,
            total_hint,
            MAX_BINARY_BYTES,
            |downloaded, total| {
                on_progress(DownloadStage::Downloading { downloaded, total });
            },
        )?;
        // Explicit flush + drop closes the Windows file handle before `self_replace`.
        writer.flush().context("Failed to finalize temporary update file")?;
    }

    on_progress(DownloadStage::Verifying);
    // Digest was already verified inside `hash_reader_verified`; stage signals UI feedback.

    on_progress(DownloadStage::Replacing);
    if let Err(err) = self_replace::self_replace(tmp_guard.path()) {
        if err.kind() == std::io::ErrorKind::PermissionDenied {
            bail!(
                "Permission denied while replacing chromix.exe. Move Chromix to a user-writable folder or run it as administrator."
            );
        }
        return Err(err).context("Failed to replace running executable");
    }

    Ok(())
}

pub fn spawn_restarted_app() -> anyhow::Result<()> {
    let exe = std::env::current_exe().context("Could not determine current executable path")?;
    std::process::Command::new(exe)
        .spawn()
        .context("Failed to launch updated executable")?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::Cursor;

    #[test]
    fn version_comparison_handles_v_prefix_and_prerelease() {
        assert!(is_newer_version("1.0.0", "v1.1.0").unwrap());
        assert!(is_newer_version("1.0.0", "1.0.1").unwrap());
        assert!(!is_newer_version("1.0.0", "v1.0.0").unwrap());
        assert!(!is_newer_version("1.2.0", "v1.1.9").unwrap());
        assert!(!is_newer_version("1.0.0", "v2.0.0-beta.1").unwrap());
    }

    #[test]
    fn parse_sha256_accepts_release_format_bom_and_star() {
        let valid_hash = "db2091a35b446af83336a0c675ae4f5a2662d45e0bf8d2db4d7910fe1d3c8505";
        let sums = format!(
            "\u{feff}72a7cc77975d72791f024833c0deb00becb8c22b93b935a043250f809195f141  chromix-service.exe\r\n{}  chromix.exe\r\n",
            valid_hash.to_ascii_uppercase()
        );
        assert_eq!(parse_sha256_for_asset(&sums, "chromix.exe").unwrap(), valid_hash);

        let star_sums = format!("{valid_hash} *chromix.exe\n");
        assert_eq!(
            parse_sha256_for_asset(&star_sums, "chromix.exe").unwrap(),
            valid_hash
        );
    }

    #[test]
    fn parse_sha256_rejects_missing_or_short_hash() {
        assert!(parse_sha256_for_asset("abcd  chromix.exe", "chromix.exe").is_err());
        assert!(
            parse_sha256_for_asset(
                "72a7cc77975d72791f024833c0deb00becb8c22b93b935a043250f809195f141  other.exe",
                "chromix.exe"
            )
            .is_err()
        );
    }

    #[test]
    fn validate_release_url_restricts_to_official_https_prefix() {
        assert!(
            validate_release_url(
                "https://github.com/aymn-12/Chromix/releases/download/v1.1.0/chromix.exe"
            )
            .is_ok()
        );
        assert!(
            validate_release_url(
                "http://github.com/aymn-12/Chromix/releases/download/v1.1.0/chromix.exe"
            )
            .is_err()
        );
        assert!(
            validate_release_url(
                "https://github.com/other/Chromix/releases/download/v1.1.0/chromix.exe"
            )
            .is_err()
        );
        assert!(validate_release_url("https://evil.example/chromix.exe").is_err());
    }

    #[test]
    fn format_release_notes_normalizes_and_truncates() {
        assert_eq!(
            format_release_notes(Some("  line1\r\nline2  ")),
            "line1\nline2"
        );
        assert_eq!(
            format_release_notes(Some("   ")),
            "No release notes provided for this version."
        );
        let long = "a".repeat(MAX_NOTES_CHARS + 50);
        let formatted = format_release_notes(Some(&long));
        assert!(formatted.ends_with('…'));
        assert!(formatted.chars().count() <= MAX_NOTES_CHARS + 1);
    }

    #[test]
    fn hash_reader_verified_checks_digest_and_size_limit() {
        let payload = b"chromix-update-test-bytes";
        let expected = encode_hex_lower(&Sha256::digest(payload));

        let mut out = Vec::new();
        hash_reader_verified(
            &mut Cursor::new(payload),
            &mut out,
            &expected,
            payload.len() as u64,
            1024,
            |_, _| {},
        )
        .unwrap();
        assert_eq!(out, payload);

        let mut bad_out = Vec::new();
        assert!(
            hash_reader_verified(
                &mut Cursor::new(b"tampered-bytes"),
                &mut bad_out,
                &expected,
                14,
                1024,
                |_, _| {},
            )
            .is_err()
        );

        let mut big_out = Vec::new();
        assert!(
            hash_reader_verified(
                &mut Cursor::new(payload),
                &mut big_out,
                &expected,
                payload.len() as u64,
                4,
                |_, _| {},
            )
            .is_err()
        );
    }
}
