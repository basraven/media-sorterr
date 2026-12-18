use std::cmp::Ordering;
use std::io::{Read, Write};
use std::path::{Path, PathBuf};
use std::time::Duration;

use anyhow::{anyhow, bail, Context, Result};
use flate2::read::{DeflateDecoder, GzDecoder};
use reqwest::Client;
use serde::Deserialize;
use sha2::{Digest, Sha256};

const RELEASES_API_URL: &str =
    "https://api.github.com/repos/basraven/media-sorterr/releases/latest";
const RELEASE_DOWNLOAD_BASE: &str = "https://github.com/basraven/media-sorterr/releases/download";

#[derive(Debug, Deserialize)]
struct ReleaseInfo {
    tag_name: String,
    #[serde(default)]
    assets: Vec<ReleaseAsset>,
}

#[derive(Debug, Deserialize)]
struct ReleaseAsset {
    name: String,
    browser_download_url: String,
}

pub async fn run_update(check: bool, force: bool) -> Result<()> {
    let current = env!("CARGO_PKG_VERSION");
    let target = detect_target()?;
    let client = Client::builder()
        .user_agent(format!("media-sorterr/{current}"))
        .timeout(Duration::from_secs(300))
        .build()
        .context("build HTTP client")?;
    let token = github_token();

    println!("Checking latest release...");
    let release = fetch_latest_release(&client, token.as_deref()).await?;
    let tag = release.tag_name.trim();
    let latest = tag
        .strip_prefix('v')
        .or_else(|| tag.strip_prefix('V'))
        .unwrap_or(tag);
    let ordering = compare_versions(latest, current).ok_or_else(|| {
        anyhow!("could not parse release version {latest:?} (current version: {current:?})")
    })?;

    if check {
        println!("Current version: {current}");
        println!("Latest release:  {latest}");
        match ordering {
            Ordering::Greater => {
                println!("Update available: {current} -> {latest}");
                println!("Run `media-sorterr update` to download and install it.");
            }
            Ordering::Equal => println!("media-sorterr {current} is already up to date"),
            Ordering::Less => {
                println!("media-sorterr {current} is newer than the latest release ({latest})")
            }
        }
        return Ok(());
    }

    match ordering {
        Ordering::Equal if !force => {
            println!("media-sorterr {current} is already up to date");
            return Ok(());
        }
        Ordering::Less if !force => {
            println!(
                "media-sorterr {current} is newer than the latest release ({latest}); \
                 nothing to do (use --force to install {latest} anyway)"
            );
            return Ok(());
        }
        Ordering::Equal => println!("Reinstalling media-sorterr {latest} (--force)..."),
        Ordering::Less => {
            println!("Downgrading media-sorterr {current} -> {latest} (--force)...")
        }
        Ordering::Greater => {}
    }

    let extension = if cfg!(target_os = "windows") {
        "zip"
    } else {
        "tar.gz"
    };
    let asset_name = format!("media-sorterr-{latest}-{target}.{extension}");
    let asset_url = release
        .assets
        .iter()
        .find(|asset| asset.name == asset_name)
        .map(|asset| asset.browser_download_url.clone())
        .unwrap_or_else(|| format!("{RELEASE_DOWNLOAD_BASE}/v{latest}/{asset_name}"));
    let sums_url = release
        .assets
        .iter()
        .find(|asset| asset.name == "SHA256SUMS")
        .map(|asset| asset.browser_download_url.clone())
        .unwrap_or_else(|| format!("{RELEASE_DOWNLOAD_BASE}/v{latest}/SHA256SUMS"));

    println!("Downloading {asset_name}...");
    let archive = download_bytes(&client, &asset_url, token.as_deref(), &asset_name).await?;
    let sums_text = download_text(&client, &sums_url, token.as_deref(), "SHA256SUMS").await?;
    let expected = parse_sha256sums(&sums_text, &asset_name)
        .ok_or_else(|| anyhow!("SHA256SUMS does not contain a checksum for {asset_name}"))?;

    println!("Verifying SHA-256 checksum...");
    let actual = sha256_hex(&archive);
    if !actual.eq_ignore_ascii_case(&expected) {
        bail!(
            "SHA-256 checksum mismatch for {asset_name}\n  expected: {expected}\n  actual:   \
             {actual}\nupdate aborted; nothing was installed"
        );
    }

    let binary = extract_binary(&archive)?;
    let exe_display = std::env::current_exe()
        .map(|path| path.display().to_string())
        .unwrap_or_else(|_| "current executable".into());
    println!("Installing to {exe_display}...");
    let exe = install_binary(&binary)?;
    println!(
        "Installed media-sorterr {latest} (was {current}) at {}",
        exe.display()
    );
    println!("Restart media-sorterr (or run it again) to use the new version.");
    Ok(())
}

fn detect_target() -> Result<String> {
    let os = if cfg!(target_os = "linux") {
        "unknown-linux-musl"
    } else if cfg!(target_os = "macos") {
        "apple-darwin"
    } else if cfg!(target_os = "windows") {
        "pc-windows-msvc"
    } else {
        bail!("unsupported operating system for self-update (supported: Linux, macOS, Windows)");
    };
    let arch = if cfg!(target_arch = "x86_64") {
        "x86_64"
    } else if cfg!(target_arch = "aarch64") {
        "aarch64"
    } else if cfg!(all(target_arch = "x86", target_os = "linux")) {
        "i686"
    } else {
        bail!(
            "unsupported CPU architecture for self-update (supported: x86_64, aarch64,              and i686 on Linux)"
        );
    };
    Ok(format!("{arch}-{os}"))
}

fn github_token() -> Option<String> {
    ["GITHUB_TOKEN", "MEDIA_SORTER_GITHUB_TOKEN"]
        .iter()
        .find_map(|key| std::env::var(key).ok())
        .map(|token| token.trim().to_string())
        .filter(|token| !token.is_empty())
}

async fn fetch_latest_release(client: &Client, token: Option<&str>) -> Result<ReleaseInfo> {
    let mut request = client
        .get(RELEASES_API_URL)
        .header("Accept", "application/vnd.github+json");
    if let Some(token) = token {
        request = request.bearer_auth(token);
    }
    let response = request
        .send()
        .await
        .with_context(|| format!("request {RELEASES_API_URL}"))?;
    let status = response.status();
    if !status.is_success() {
        let body = response.text().await.unwrap_or_default();
        let snippet: String = body.trim().chars().take(300).collect();
        let hint = if matches!(status.as_u16(), 401 | 403 | 404) {
            " (set GITHUB_TOKEN or MEDIA_SORTER_GITHUB_TOKEN for private repositories or rate \
             limits)"
        } else {
            ""
        };
        let suffix = if snippet.is_empty() {
            String::new()
        } else {
            format!(": {snippet}")
        };
        bail!("GitHub API returned HTTP {status} while checking the latest release{hint}{suffix}");
    }
    response
        .json::<ReleaseInfo>()
        .await
        .context("parse GitHub release response")
}

async fn download_bytes(
    client: &Client,
    url: &str,
    token: Option<&str>,
    what: &str,
) -> Result<Vec<u8>> {
    let mut request = client.get(url);
    if let Some(token) = token {
        request = request.bearer_auth(token);
    }
    let response = request
        .send()
        .await
        .with_context(|| format!("download {what} from {url}"))?;
    let status = response.status();
    if !status.is_success() {
        let body = response.text().await.unwrap_or_default();
        let snippet: String = body.trim().chars().take(200).collect();
        let suffix = if snippet.is_empty() {
            String::new()
        } else {
            format!(": {snippet}")
        };
        bail!("failed to download {what}: HTTP {status} from {url}{suffix}");
    }
    let bytes = response
        .bytes()
        .await
        .with_context(|| format!("read {what} download"))?;
    Ok(bytes.to_vec())
}

async fn download_text(
    client: &Client,
    url: &str,
    token: Option<&str>,
    what: &str,
) -> Result<String> {
    let bytes = download_bytes(client, url, token, what).await?;
    String::from_utf8(bytes).with_context(|| format!("{what} is not valid UTF-8"))
}

fn parse_sha256sums(text: &str, asset_name: &str) -> Option<String> {
    for line in text.lines() {
        let mut parts = line.split_whitespace();
        let Some(hash) = parts.next() else {
            continue;
        };
        let Some(name) = parts.next() else {
            continue;
        };
        let name = name.trim_start_matches('*');
        let name = name.strip_prefix("./").unwrap_or(name);
        if name == asset_name && hash.len() == 64 && hash.chars().all(|c| c.is_ascii_hexdigit()) {
            return Some(hash.to_ascii_lowercase());
        }
    }
    None
}

fn sha256_hex(bytes: &[u8]) -> String {
    let mut hasher = Sha256::new();
    hasher.update(bytes);
    hex::encode(hasher.finalize())
}

fn extract_binary(archive: &[u8]) -> Result<Vec<u8>> {
    if cfg!(target_os = "windows") {
        extract_zip_binary(archive)
    } else {
        extract_tar_gz_binary(archive)
    }
}

fn extract_tar_gz_binary(archive: &[u8]) -> Result<Vec<u8>> {
    let decoder = GzDecoder::new(archive);
    let mut tar = tar::Archive::new(decoder);
    for entry in tar.entries().context("read release archive entries")? {
        let mut entry = entry.context("read release archive entry")?;
        if !entry.header().entry_type().is_file() {
            continue;
        }
        let path = entry
            .path()
            .context("read release archive entry path")?
            .into_owned();
        let file_name = path
            .file_name()
            .and_then(|name| name.to_str())
            .unwrap_or("");
        if file_name == "media-sorterr" || path.to_string_lossy().ends_with("/media-sorterr") {
            let mut bytes = Vec::new();
            entry
                .read_to_end(&mut bytes)
                .context("read media-sorterr from release archive")?;
            return Ok(bytes);
        }
    }
    bail!("release archive did not contain a media-sorterr binary")
}

fn extract_zip_binary(archive: &[u8]) -> Result<Vec<u8>> {
    const CENTRAL_SIG: u32 = 0x0201_4b50;
    const LOCAL_SIG: u32 = 0x0403_4b50;

    let eocd = find_eocd(archive)?;
    let total_entries = zip_read_u16(archive, eocd + 10)? as usize;
    let cd_size = zip_read_u32(archive, eocd + 12)? as usize;
    let cd_offset = zip_read_u32(archive, eocd + 16)? as usize;
    if total_entries == usize::from(u16::MAX)
        || cd_size == u32::MAX as usize
        || cd_offset == u32::MAX as usize
    {
        bail!("ZIP64 release archives are not supported for self-update");
    }
    let cd_end = cd_offset
        .checked_add(cd_size)
        .ok_or_else(|| anyhow!("ZIP central directory offset overflow"))?;
    if cd_end > archive.len() {
        bail!("ZIP central directory is out of bounds");
    }

    let mut cursor = cd_offset;
    for _ in 0..total_entries {
        if cursor + 46 > archive.len() {
            bail!("truncated ZIP central directory");
        }
        if zip_read_u32(archive, cursor)? != CENTRAL_SIG {
            bail!("invalid ZIP central directory entry");
        }
        let flags = zip_read_u16(archive, cursor + 8)?;
        let method = zip_read_u16(archive, cursor + 10)?;
        let compressed_size = zip_read_u32(archive, cursor + 20)?;
        let uncompressed_size = zip_read_u32(archive, cursor + 24)?;
        let name_len = zip_read_u16(archive, cursor + 28)? as usize;
        let extra_len = zip_read_u16(archive, cursor + 30)? as usize;
        let comment_len = zip_read_u16(archive, cursor + 32)? as usize;
        let local_offset = zip_read_u32(archive, cursor + 42)?;

        let name_start = cursor + 46;
        let name_end = name_start
            .checked_add(name_len)
            .ok_or_else(|| anyhow!("ZIP entry name offset overflow"))?;
        let name_bytes = archive
            .get(name_start..name_end)
            .ok_or_else(|| anyhow!("truncated ZIP entry name"))?;
        let name = String::from_utf8_lossy(name_bytes);
        let next_cursor = name_end
            .checked_add(extra_len)
            .and_then(|value| value.checked_add(comment_len))
            .ok_or_else(|| anyhow!("ZIP central directory offset overflow"))?;

        let normalized = name.replace('\\', "/");
        let is_target = normalized.rsplit('/').next() == Some("media-sorterr.exe");
        if !is_target {
            cursor = next_cursor;
            continue;
        }
        if flags & 0x0001 != 0 {
            bail!("ZIP entry {name} is encrypted");
        }
        if compressed_size == u32::MAX || uncompressed_size == u32::MAX || local_offset == u32::MAX
        {
            bail!("ZIP64 entry {name} is not supported for self-update");
        }
        if method != 0 && method != 8 {
            bail!("unsupported ZIP compression method {method} for {name}");
        }

        let local = local_offset as usize;
        if zip_read_u32(archive, local)? != LOCAL_SIG {
            bail!("invalid ZIP local file header for {name}");
        }
        let local_name_len = zip_read_u16(archive, local + 26)? as usize;
        let local_extra_len = zip_read_u16(archive, local + 28)? as usize;
        let data_start = local
            .checked_add(30)
            .and_then(|value| value.checked_add(local_name_len))
            .and_then(|value| value.checked_add(local_extra_len))
            .ok_or_else(|| anyhow!("ZIP local header offset overflow"))?;
        let data_end = data_start
            .checked_add(compressed_size as usize)
            .ok_or_else(|| anyhow!("ZIP entry data offset overflow"))?;
        let compressed = archive
            .get(data_start..data_end)
            .ok_or_else(|| anyhow!("ZIP entry data for {name} is out of bounds"))?;

        let mut out = Vec::with_capacity(uncompressed_size as usize);
        match method {
            0 => {
                if compressed.len() != uncompressed_size as usize {
                    bail!("stored ZIP entry {name} has inconsistent size");
                }
                out.extend_from_slice(compressed);
            }
            8 => {
                let mut decoder = DeflateDecoder::new(compressed);
                decoder
                    .read_to_end(&mut out)
                    .with_context(|| format!("decompress ZIP entry {name}"))?;
                if out.len() != uncompressed_size as usize {
                    bail!(
                        "decompressed ZIP entry {name} has unexpected size ({} != {})",
                        out.len(),
                        uncompressed_size
                    );
                }
            }
            _ => unreachable!(),
        }
        return Ok(out);
    }
    bail!("release archive did not contain media-sorterr.exe")
}

fn find_eocd(archive: &[u8]) -> Result<usize> {
    if archive.len() < 22 {
        bail!("release archive is too small to be a ZIP file");
    }
    let min = archive.len().saturating_sub(22 + u16::MAX as usize);
    for offset in (min..=archive.len() - 22).rev() {
        if archive[offset] == 0x50
            && archive[offset + 1] == 0x4b
            && archive[offset + 2] == 0x05
            && archive[offset + 3] == 0x06
        {
            let comment_len =
                u16::from_le_bytes([archive[offset + 20], archive[offset + 21]]) as usize;
            if offset + 22 + comment_len <= archive.len() {
                return Ok(offset);
            }
        }
    }
    bail!("could not locate ZIP end of central directory")
}

fn zip_read_u16(archive: &[u8], offset: usize) -> Result<u16> {
    let bytes = archive
        .get(offset..offset + 2)
        .ok_or_else(|| anyhow!("truncated ZIP archive"))?;
    Ok(u16::from_le_bytes([bytes[0], bytes[1]]))
}

fn zip_read_u32(archive: &[u8], offset: usize) -> Result<u32> {
    let bytes = archive
        .get(offset..offset + 4)
        .ok_or_else(|| anyhow!("truncated ZIP archive"))?;
    Ok(u32::from_le_bytes([bytes[0], bytes[1], bytes[2], bytes[3]]))
}

fn install_binary(bytes: &[u8]) -> Result<PathBuf> {
    let exe = std::env::current_exe().context("resolve current executable path")?;
    let dir = exe
        .parent()
        .ok_or_else(|| {
            anyhow!(
                "current executable has no parent directory: {}",
                exe.display()
            )
        })?
        .to_path_buf();
    let pid = std::process::id();
    let exe_name = exe
        .file_name()
        .map(|name| name.to_string_lossy().into_owned())
        .unwrap_or_else(|| "media-sorterr".into());
    cleanup_stale_old_files(&dir, &exe_name);

    let tmp = dir.join(format!(".media-sorterr-update-{pid}.tmp"));
    let write_result = (|| -> Result<()> {
        let mut file = std::fs::File::create(&tmp)
            .with_context(|| format!("create temporary update file {}", tmp.display()))?;
        file.write_all(bytes)
            .with_context(|| format!("write temporary update file {}", tmp.display()))?;
        file.sync_all()
            .with_context(|| format!("flush temporary update file {}", tmp.display()))?;
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            std::fs::set_permissions(&tmp, std::fs::Permissions::from_mode(0o755))
                .with_context(|| format!("set executable permission on {}", tmp.display()))?;
        }
        Ok(())
    })();
    if let Err(err) = write_result {
        let _ = std::fs::remove_file(&tmp);
        return Err(err).with_context(|| {
            format!(
                "prepare update in {} (check folder permissions; on Unix try sudo if \
                 media-sorterr is installed system-wide)",
                dir.display()
            )
        });
    }

    if cfg!(windows) {
        let old = dir.join(format!("{exe_name}.old-{pid}"));
        if old.exists() {
            let _ = std::fs::remove_file(&old);
        }
        if let Err(err) = std::fs::rename(&exe, &old) {
            let _ = std::fs::remove_file(&tmp);
            return Err(err).with_context(|| {
                format!(
                    "move {} aside for update (check permissions; try running as Administrator \
                     if media-sorterr is installed system-wide)",
                    exe.display()
                )
            });
        }
        if let Err(err) = std::fs::rename(&tmp, &exe) {
            let _ = std::fs::remove_file(&tmp);
            if let Err(restore_err) = std::fs::rename(&old, &exe) {
                bail!(
                    "installing update failed: {err}; restoring the original executable also \
                     failed: {restore_err} (original left at {})",
                    old.display()
                );
            }
            return Err(err).with_context(|| {
                format!(
                    "replace {} (check permissions; try running as Administrator if \
                     media-sorterr is installed system-wide)",
                    exe.display()
                )
            });
        }
        // The old binary may still be locked by this process; remove best-effort.
        let _ = std::fs::remove_file(&old);
    } else if let Err(err) = std::fs::rename(&tmp, &exe) {
        let _ = std::fs::remove_file(&tmp);
        return Err(err).with_context(|| {
            format!(
                "replace {} (check permissions; on Unix try sudo if media-sorterr is installed \
                 system-wide)",
                exe.display()
            )
        });
    }
    Ok(exe)
}

fn cleanup_stale_old_files(dir: &Path, exe_name: &str) {
    let prefix = format!("{exe_name}.old-");
    let Ok(entries) = std::fs::read_dir(dir) else {
        return;
    };
    for entry in entries.flatten() {
        let file_name = entry.file_name();
        let Some(file_name) = file_name.to_str() else {
            continue;
        };
        if file_name.starts_with(&prefix) {
            let _ = std::fs::remove_file(entry.path());
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
struct ParsedVersion {
    numeric: Vec<u64>,
    prerelease: Option<String>,
}

fn parse_version(input: &str) -> Option<ParsedVersion> {
    let trimmed = input.trim();
    let trimmed = trimmed
        .strip_prefix('v')
        .or_else(|| trimmed.strip_prefix('V'))
        .unwrap_or(trimmed);
    if trimmed.is_empty() {
        return None;
    }
    let without_build = trimmed
        .split_once('+')
        .map_or(trimmed, |(version, _)| version);
    let (core, prerelease) = match without_build.split_once('-') {
        Some((core, pre)) => (core, Some(pre.to_string())),
        None => (without_build, None),
    };
    if core.is_empty() {
        return None;
    }
    let mut numeric = Vec::new();
    for part in core.split('.') {
        if part.is_empty() {
            return None;
        }
        let digits: String = part.chars().take_while(|c| c.is_ascii_digit()).collect();
        if digits.is_empty() {
            return None;
        }
        numeric.push(digits.parse().ok()?);
    }
    let prerelease = prerelease.filter(|pre| !pre.is_empty());
    Some(ParsedVersion {
        numeric,
        prerelease,
    })
}

fn compare_versions(a: &str, b: &str) -> Option<Ordering> {
    let a = parse_version(a)?;
    let b = parse_version(b)?;
    let len = a.numeric.len().max(b.numeric.len());
    for index in 0..len {
        let left = a.numeric.get(index).copied().unwrap_or(0);
        let right = b.numeric.get(index).copied().unwrap_or(0);
        match left.cmp(&right) {
            Ordering::Equal => {}
            ordering => return Some(ordering),
        }
    }
    match (&a.prerelease, &b.prerelease) {
        (None, None) => Some(Ordering::Equal),
        (None, Some(_)) => Some(Ordering::Greater),
        (Some(_), None) => Some(Ordering::Less),
        (Some(left), Some(right)) => Some(compare_prerelease(left, right)),
    }
}

fn compare_prerelease(a: &str, b: &str) -> Ordering {
    let mut a_parts = a.split('.');
    let mut b_parts = b.split('.');
    loop {
        match (a_parts.next(), b_parts.next()) {
            (None, None) => return Ordering::Equal,
            (None, Some(_)) => return Ordering::Less,
            (Some(_), None) => return Ordering::Greater,
            (Some(left), Some(right)) => match compare_prerelease_identifier(left, right) {
                Ordering::Equal => {}
                ordering => return ordering,
            },
        }
    }
}

fn compare_prerelease_identifier(a: &str, b: &str) -> Ordering {
    let a_numeric = (!a.is_empty() && a.chars().all(|c| c.is_ascii_digit()))
        .then(|| a.parse::<u64>().ok())
        .flatten();
    let b_numeric = (!b.is_empty() && b.chars().all(|c| c.is_ascii_digit()))
        .then(|| b.parse::<u64>().ok())
        .flatten();
    match (a_numeric, b_numeric) {
        (Some(left), Some(right)) => left.cmp(&right),
        (Some(_), None) => Ordering::Less,
        (None, Some(_)) => Ordering::Greater,
        (None, None) => a.cmp(b),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use flate2::write::{DeflateEncoder, GzEncoder};

    struct ZipFixture<'a> {
        name: &'a str,
        data: &'a [u8],
        deflate: bool,
        data_descriptor: bool,
    }

    fn build_tar_gz(path: &str, data: &[u8]) -> Vec<u8> {
        let encoder = GzEncoder::new(Vec::new(), flate2::Compression::default());
        let mut builder = tar::Builder::new(encoder);
        let mut header = tar::Header::new_gnu();
        header.set_size(data.len() as u64);
        header.set_mode(0o755);
        header.set_cksum();
        builder.append_data(&mut header, path, data).unwrap();
        builder.into_inner().unwrap().finish().unwrap()
    }

    fn build_zip(entries: &[ZipFixture<'_>]) -> Vec<u8> {
        let mut local_and_data = Vec::new();
        let mut central = Vec::new();
        for entry in entries {
            let local_offset = local_and_data.len() as u32;
            let name = entry.name.as_bytes();
            let compressed = if entry.deflate {
                let mut encoder = DeflateEncoder::new(Vec::new(), flate2::Compression::default());
                encoder.write_all(entry.data).unwrap();
                encoder.finish().unwrap()
            } else {
                entry.data.to_vec()
            };
            let flags: u16 = if entry.data_descriptor { 0x0008 } else { 0 };
            let method: u16 = if entry.deflate { 8 } else { 0 };

            local_and_data.extend_from_slice(&0x0403_4b50u32.to_le_bytes());
            local_and_data.extend_from_slice(&20u16.to_le_bytes());
            local_and_data.extend_from_slice(&flags.to_le_bytes());
            local_and_data.extend_from_slice(&method.to_le_bytes());
            local_and_data.extend_from_slice(&0u16.to_le_bytes());
            local_and_data.extend_from_slice(&0u16.to_le_bytes());
            local_and_data.extend_from_slice(&0u32.to_le_bytes());
            let (local_compressed, local_uncompressed) = if entry.data_descriptor {
                (0u32, 0u32)
            } else {
                (compressed.len() as u32, entry.data.len() as u32)
            };
            local_and_data.extend_from_slice(&local_compressed.to_le_bytes());
            local_and_data.extend_from_slice(&local_uncompressed.to_le_bytes());
            local_and_data.extend_from_slice(&(name.len() as u16).to_le_bytes());
            local_and_data.extend_from_slice(&0u16.to_le_bytes());
            local_and_data.extend_from_slice(name);
            local_and_data.extend_from_slice(&compressed);
            if entry.data_descriptor {
                local_and_data.extend_from_slice(&0x0807_4b50u32.to_le_bytes());
                local_and_data.extend_from_slice(&0u32.to_le_bytes());
                local_and_data.extend_from_slice(&(compressed.len() as u32).to_le_bytes());
                local_and_data.extend_from_slice(&(entry.data.len() as u32).to_le_bytes());
            }

            central.extend_from_slice(&0x0201_4b50u32.to_le_bytes());
            central.extend_from_slice(&20u16.to_le_bytes());
            central.extend_from_slice(&20u16.to_le_bytes());
            central.extend_from_slice(&flags.to_le_bytes());
            central.extend_from_slice(&method.to_le_bytes());
            central.extend_from_slice(&0u16.to_le_bytes());
            central.extend_from_slice(&0u16.to_le_bytes());
            central.extend_from_slice(&0u32.to_le_bytes());
            central.extend_from_slice(&(compressed.len() as u32).to_le_bytes());
            central.extend_from_slice(&(entry.data.len() as u32).to_le_bytes());
            central.extend_from_slice(&(name.len() as u16).to_le_bytes());
            central.extend_from_slice(&0u16.to_le_bytes());
            central.extend_from_slice(&0u16.to_le_bytes());
            central.extend_from_slice(&0u16.to_le_bytes());
            central.extend_from_slice(&0u16.to_le_bytes());
            central.extend_from_slice(&0u32.to_le_bytes());
            central.extend_from_slice(&local_offset.to_le_bytes());
            central.extend_from_slice(name);
        }
        let cd_offset = local_and_data.len() as u32;
        let cd_size = central.len() as u32;
        let mut out = local_and_data;
        out.extend_from_slice(&central);
        out.extend_from_slice(&0x0605_4b50u32.to_le_bytes());
        out.extend_from_slice(&0u16.to_le_bytes());
        out.extend_from_slice(&0u16.to_le_bytes());
        out.extend_from_slice(&(entries.len() as u16).to_le_bytes());
        out.extend_from_slice(&(entries.len() as u16).to_le_bytes());
        out.extend_from_slice(&cd_size.to_le_bytes());
        out.extend_from_slice(&cd_offset.to_le_bytes());
        out.extend_from_slice(&0u16.to_le_bytes());
        out
    }

    #[test]
    fn version_comparison_is_numeric_and_handles_prereleases() {
        assert_eq!(compare_versions("0.2.2", "0.2.1"), Some(Ordering::Greater));
        assert_eq!(compare_versions("v0.2.1", "0.2.1"), Some(Ordering::Equal));
        assert_eq!(compare_versions("0.2", "0.2.0"), Some(Ordering::Equal));
        assert_eq!(compare_versions("0.3.0", "0.2.9"), Some(Ordering::Greater));
        assert_eq!(compare_versions("0.2.1", "0.10.0"), Some(Ordering::Less));
        assert_eq!(
            compare_versions("0.3.0-rc.1", "0.3.0"),
            Some(Ordering::Less)
        );
        assert_eq!(
            compare_versions("0.3.0", "0.3.0-rc.1"),
            Some(Ordering::Greater)
        );
        assert_eq!(
            compare_versions("0.3.0-beta.10", "0.3.0-beta.2"),
            Some(Ordering::Greater)
        );
        assert_eq!(compare_versions("not-a-version", "0.2.1"), None);
    }

    #[test]
    fn parses_sha256sums_formats() {
        let hash_a = "a".repeat(64);
        let hash_b = "b".repeat(64);
        let sums = format!(
            "{hash_a}  ./media-sorterr-0.2.2-x86_64-unknown-linux-musl.tar.gz\n\
             {hash_b} *media-sorterr-0.2.2-x86_64-pc-windows-msvc.zip\n"
        );
        assert_eq!(
            parse_sha256sums(
                &sums,
                "media-sorterr-0.2.2-x86_64-unknown-linux-musl.tar.gz"
            ),
            Some(hash_a)
        );
        assert_eq!(
            parse_sha256sums(&sums, "media-sorterr-0.2.2-x86_64-pc-windows-msvc.zip"),
            Some(hash_b)
        );
        assert_eq!(parse_sha256sums(&sums, "other.tar.gz"), None);
    }

    #[test]
    fn sha256_matches_known_vector() {
        assert_eq!(
            sha256_hex(b"abc"),
            "ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad"
        );
    }

    #[test]
    fn extracts_binary_from_tar_gz() {
        let archive = build_tar_gz(
            "media-sorterr-0.2.2-x86_64-unknown-linux-musl/media-sorterr",
            b"new-unix-binary",
        );
        assert_eq!(extract_tar_gz_binary(&archive).unwrap(), b"new-unix-binary");
        let no_binary = build_tar_gz("media-sorterr-0.2.2/README.md", b"readme");
        assert!(extract_tar_gz_binary(&no_binary).is_err());
    }

    #[test]
    fn extracts_binary_from_zip_stored_deflated_and_descriptor() {
        for deflate in [false, true] {
            for data_descriptor in [false, true] {
                let archive = build_zip(&[
                    ZipFixture {
                        name: "media-sorterr-0.2.2-x86_64-pc-windows-msvc/README.md",
                        data: b"readme",
                        deflate: false,
                        data_descriptor: false,
                    },
                    ZipFixture {
                        name: "media-sorterr-0.2.2-x86_64-pc-windows-msvc/media-sorterr.exe",
                        data: b"new-windows-binary",
                        deflate,
                        data_descriptor,
                    },
                ]);
                assert_eq!(extract_zip_binary(&archive).unwrap(), b"new-windows-binary");
            }
        }
        let no_binary = build_zip(&[ZipFixture {
            name: "README.md",
            data: b"readme",
            deflate: false,
            data_descriptor: false,
        }]);
        assert!(extract_zip_binary(&no_binary).is_err());
    }
}
