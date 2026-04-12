use std::{
    future::Future,
    io::ErrorKind,
    path::Path,
    path::PathBuf,
    pin::Pin,
    sync::Arc,
    time::{SystemTime, UNIX_EPOCH},
};

use boot_recipe::{Architecture, BootMode, DistroId, get_recipe, get_recipe_for};
use reqwest::{
    Client, StatusCode,
    header::{CONTENT_LENGTH, CONTENT_RANGE, HeaderMap, RANGE},
};
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use thiserror::Error;
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::process::Command;
use tokio::sync::Mutex;
use tracing::{debug, info, warn};

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct CacheEntry {
    pub distro_id: DistroId,
    pub boot_mode: BootMode,
    pub arch: Architecture,
    pub logical_name: String,
    pub relative_path: String,
    pub source_url: String,
    pub local_path: String,
    pub status: CacheStatus,
    pub last_synced_at: Option<u64>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub enum CacheStatus {
    Missing,
    Cached,
    Refreshed,
}

#[derive(Clone)]
pub struct ImageCache {
    root: PathBuf,
    downloader: Arc<dyn AssetDownloader>,
    manifest_lock: Arc<Mutex<()>>,
}

pub type DownloadFuture = Pin<Box<dyn Future<Output = Result<String, CacheError>> + Send>>;

pub trait AssetDownloader: Send + Sync {
    fn download(&self, url: &str, destination: &Path) -> DownloadFuture;
}

#[derive(Debug, Clone)]
struct ReqwestDownloader {
    client: Client,
    config: DownloadConfig,
}

const MULTIPART_MIN_FILE_SIZE_BYTES: u64 = 512 * 1024 * 1024;
const MULTIPART_TARGET_PART_SIZE_BYTES: u64 = 256 * 1024 * 1024;
const MULTIPART_MAX_PARTS: usize = 4;
const COPY_BUFFER_SIZE_BYTES: usize = 64 * 1024;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct DownloadConfig {
    multipart_min_file_size_bytes: u64,
    multipart_target_part_size_bytes: u64,
    multipart_max_parts: usize,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Sha256Command {
    Sha256sum,
    Shasum,
    Openssl,
}

impl AssetDownloader for ReqwestDownloader {
    fn download(&self, url: &str, destination: &Path) -> DownloadFuture {
        let url = url.to_owned();
        let destination = destination.to_path_buf();
        let downloader = self.clone();
        Box::pin(async move { downloader.download_with_fallback(&url, &destination).await })
    }
}

impl Default for ReqwestDownloader {
    fn default() -> Self {
        Self {
            client: Client::new(),
            config: DownloadConfig::default(),
        }
    }
}

impl Default for DownloadConfig {
    fn default() -> Self {
        Self {
            multipart_min_file_size_bytes: MULTIPART_MIN_FILE_SIZE_BYTES,
            multipart_target_part_size_bytes: MULTIPART_TARGET_PART_SIZE_BYTES,
            multipart_max_parts: MULTIPART_MAX_PARTS,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct MultipartPlan {
    total_size: u64,
    part_count: usize,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct ByteRange {
    index: usize,
    start: u64,
    end_inclusive: u64,
}

impl ByteRange {
    fn len(self) -> u64 {
        self.end_inclusive - self.start + 1
    }

    fn header_value(self) -> String {
        format!("bytes={}-{}", self.start, self.end_inclusive)
    }
}

impl ReqwestDownloader {
    async fn download_with_fallback(
        &self,
        url: &str,
        destination: &Path,
    ) -> Result<String, CacheError> {
        if let Some(plan) = self.multipart_plan(url).await {
            match self.multipart_download(url, destination, plan).await {
                Ok(sha256) => return Ok(sha256),
                Err(error) => {
                    warn!(
                        source_url = %url,
                        destination = %destination.display(),
                        ?error,
                        "multipart download failed; falling back to serial download"
                    );
                }
            }
        }

        self.serial_download(url, destination).await
    }

    async fn serial_download(&self, url: &str, destination: &Path) -> Result<String, CacheError> {
        let mut response = self.client.get(url).send().await?.error_for_status()?;
        let tmp_path = destination.with_extension("download");
        let mut file = tokio::fs::File::create(&tmp_path).await?;
        let mut hasher = Sha256::new();

        while let Some(chunk) = response.chunk().await? {
            hasher.update(&chunk);
            file.write_all(&chunk).await?;
        }

        file.flush().await?;
        drop(file);
        tokio::fs::rename(&tmp_path, destination).await?;

        Ok(sha256_hex(hasher.finalize().as_slice()))
    }

    async fn multipart_plan(&self, url: &str) -> Option<MultipartPlan> {
        let response = match self.client.head(url).send().await {
            Ok(response) => response,
            Err(error) => {
                debug!(source_url = %url, ?error, "multipart probe head request failed");
                return None;
            }
        };

        let response = match response.error_for_status() {
            Ok(response) => response,
            Err(error) => {
                debug!(source_url = %url, ?error, "multipart probe head request returned error status");
                return None;
            }
        };

        let Some(total_size) = response_content_length(response.headers()) else {
            debug!(source_url = %url, "multipart probe missing content-length");
            return None;
        };

        if total_size < self.config.multipart_min_file_size_bytes {
            debug!(
                source_url = %url,
                total_size,
                min_size = self.config.multipart_min_file_size_bytes,
                "multipart probe skipped because file is below threshold"
            );
            return None;
        }

        let probe = match self.client.get(url).header(RANGE, "bytes=0-0").send().await {
            Ok(response) => response,
            Err(error) => {
                debug!(source_url = %url, ?error, "multipart probe range request failed");
                return None;
            }
        };

        if probe.status() != StatusCode::PARTIAL_CONTENT {
            debug!(
                source_url = %url,
                status = %probe.status(),
                "multipart probe skipped because range request did not return partial content"
            );
            return None;
        }

        match parse_content_range(probe.headers()) {
            Some((0, 0, range_total)) if range_total == total_size => {}
            Some((start, end, range_total)) => {
                debug!(
                    source_url = %url,
                    head_total = total_size,
                    range_total,
                    start,
                    end,
                    "multipart probe skipped because range probe returned unexpected content-range"
                );
                return None;
            }
            None => {
                debug!(
                    source_url = %url,
                    "multipart probe skipped because content-range header is missing or invalid"
                );
                return None;
            }
        }

        let part_count =
            usize::try_from(total_size.div_ceil(self.config.multipart_target_part_size_bytes))
                .ok()
                .map(|count| count.clamp(2, self.config.multipart_max_parts))
                .unwrap_or(self.config.multipart_max_parts);

        Some(MultipartPlan {
            total_size,
            part_count,
        })
    }

    async fn multipart_download(
        &self,
        url: &str,
        destination: &Path,
        plan: MultipartPlan,
    ) -> Result<String, CacheError> {
        let tmp_path = destination.with_extension("download");
        let ranges = split_byte_ranges(plan.total_size, plan.part_count);
        let part_paths: Vec<PathBuf> = ranges
            .iter()
            .map(|range| multipart_part_path(destination, range.index))
            .collect();

        debug!(
            source_url = %url,
            destination = %destination.display(),
            total_size = plan.total_size,
            part_count = plan.part_count,
            "starting multipart download"
        );

        let result = async {
            self.download_parts(url, &ranges, &part_paths).await?;
            let sha256 = merge_part_files(&part_paths, &tmp_path).await?;
            tokio::fs::rename(&tmp_path, destination).await?;
            Ok(sha256)
        }
        .await;

        if let Err(ref error) = result {
            debug!(
                source_url = %url,
                destination = %destination.display(),
                ?error,
                "cleaning up failed multipart download artifacts"
            );
            cleanup_files(&part_paths).await;
            cleanup_files(std::slice::from_ref(&tmp_path)).await;
        }

        result
    }

    async fn download_parts(
        &self,
        url: &str,
        ranges: &[ByteRange],
        part_paths: &[PathBuf],
    ) -> Result<(), CacheError> {
        let mut handles = Vec::with_capacity(ranges.len());

        for (range, part_path) in ranges.iter().zip(part_paths) {
            let client = self.client.clone();
            let url = url.to_string();
            let range = *range;
            let part_path = part_path.clone();
            handles.push(tokio::spawn(async move {
                download_part(client, &url, range, &part_path).await
            }));
        }

        for handle in handles {
            match handle.await {
                Ok(Ok(())) => {}
                Ok(Err(error)) => return Err(error),
                Err(error) => {
                    return Err(CacheError::Multipart(format!(
                        "multipart task failed to join: {error}"
                    )));
                }
            }
        }

        Ok(())
    }
}

impl ImageCache {
    pub async fn new(root: impl Into<PathBuf>) -> Result<Self, CacheError> {
        Self::with_downloader(root, Arc::new(ReqwestDownloader::default())).await
    }

    pub async fn with_downloader(
        root: impl Into<PathBuf>,
        downloader: Arc<dyn AssetDownloader>,
    ) -> Result<Self, CacheError> {
        let root = root.into();
        tokio::fs::create_dir_all(&root).await?;
        Ok(Self {
            root,
            downloader,
            manifest_lock: Arc::new(Mutex::new(())),
        })
    }

    pub async fn refresh_distro(&self, distro: DistroId) -> Result<Vec<CacheEntry>, CacheError> {
        self.refresh_distro_modes(distro, None).await
    }

    pub async fn refresh_distro_mode(
        &self,
        distro: DistroId,
        mode: BootMode,
    ) -> Result<Vec<CacheEntry>, CacheError> {
        self.refresh_distro_modes(distro, Some(mode)).await
    }

    pub async fn refresh_distro_mode_for_arch(
        &self,
        distro: DistroId,
        mode: BootMode,
        arch: Architecture,
    ) -> Result<Vec<CacheEntry>, CacheError> {
        self.refresh_distro_modes_for_arch(distro, vec![(mode, arch)])
            .await
    }

    async fn refresh_distro_modes(
        &self,
        distro: DistroId,
        mode_filter: Option<BootMode>,
    ) -> Result<Vec<CacheEntry>, CacheError> {
        let modes: Vec<(BootMode, Architecture)> = match mode_filter {
            Some(mode) => vec![(mode, Architecture::X86_64)],
            None => vec![
                (BootMode::Bios, Architecture::X86_64),
                (BootMode::Uefi, Architecture::X86_64),
            ],
        };
        self.refresh_distro_modes_for_arch(distro, modes).await
    }

    async fn refresh_distro_modes_for_arch(
        &self,
        distro: DistroId,
        modes: Vec<(BootMode, Architecture)>,
    ) -> Result<Vec<CacheEntry>, CacheError> {
        info!(%distro, cache_root = %self.root.display(), "refreshing distro cache");
        let _manifest_guard = self.manifest_lock.lock().await;
        let mut manifest = self.load_manifest().await?;
        let mut entries = Vec::new();

        for (mode, arch) in modes {
            let recipe = if arch == Architecture::X86_64 {
                get_recipe(distro, mode)?
            } else {
                get_recipe_for(distro, mode, arch)?
            };
            for asset in recipe.assets {
                let storage_path = storage_relative_path(&asset.relative_path, mode, arch);
                let storage_key = storage_path.to_string_lossy().replace('\\', "/");
                let path = self.root.join(&storage_path);
                if let Some(parent) = path.parent() {
                    tokio::fs::create_dir_all(parent).await?;
                }

                let modified = file_modified_unix(&path).await?;

                let (status, synced_at, sha256) = if modified.is_none() {
                    info!(
                        %distro,
                        ?mode,
                        logical_name = %asset.logical_name,
                        relative_path = %asset.relative_path,
                        local_path = %path.display(),
                        "cache miss; downloading asset"
                    );
                    self.download_and_store_asset(&path, &asset.source_url)
                        .await?
                } else {
                    let local_sha256 = sha256_file(&path).await?;
                    if let Some(entry) = manifest.entry_for(&storage_key) {
                        if entry.sha256 == local_sha256 && entry.source_url == asset.source_url {
                            debug!(
                                %distro,
                                ?mode,
                                logical_name = %asset.logical_name,
                                relative_path = %asset.relative_path,
                                local_path = %path.display(),
                                "cache hit; manifest sha/source_url match"
                            );
                            (CacheStatus::Cached, entry.synced_at, local_sha256)
                        } else {
                            info!(
                                %distro,
                                ?mode,
                                logical_name = %asset.logical_name,
                                relative_path = %asset.relative_path,
                                local_path = %path.display(),
                                "cache stale; re-downloading asset"
                            );
                            self.download_and_store_asset(&path, &asset.source_url)
                                .await?
                        }
                    } else {
                        info!(
                            %distro,
                            ?mode,
                            logical_name = %asset.logical_name,
                            relative_path = %asset.relative_path,
                            local_path = %path.display(),
                            "cache file present without manifest entry; adopting local file"
                        );
                        (
                            CacheStatus::Cached,
                            modified.unwrap_or_else(now_unix),
                            local_sha256,
                        )
                    }
                };

                manifest.upsert(ManifestEntry {
                    storage_path: storage_key,
                    source_url: asset.source_url.clone(),
                    sha256,
                    synced_at,
                });

                entries.push(CacheEntry {
                    distro_id: distro,
                    boot_mode: mode,
                    arch,
                    logical_name: asset.logical_name,
                    relative_path: asset.relative_path,
                    source_url: asset.source_url,
                    local_path: path.display().to_string(),
                    status,
                    last_synced_at: Some(synced_at),
                });
            }
        }

        self.save_manifest(&manifest).await?;
        info!(%distro, asset_count = entries.len(), "cache refresh completed");
        Ok(entries)
    }

    pub async fn status_for_distro(&self, distro: DistroId) -> Result<Vec<CacheEntry>, CacheError> {
        self.status_for_distro_with_uefi_arch(distro, Architecture::X86_64)
            .await
    }

    pub async fn status_for_distro_with_uefi_arch(
        &self,
        distro: DistroId,
        uefi_arch: Architecture,
    ) -> Result<Vec<CacheEntry>, CacheError> {
        debug!(%distro, cache_root = %self.root.display(), "reading cache status");
        let manifest = self.load_manifest().await?;
        let mut entries = Vec::new();

        for mode in [BootMode::Bios, BootMode::Uefi] {
            let arch = if mode == BootMode::Uefi {
                uefi_arch
            } else {
                Architecture::X86_64
            };
            let recipe = if arch == Architecture::X86_64 {
                get_recipe(distro, mode)?
            } else {
                get_recipe_for(distro, mode, arch)?
            };
            for asset in recipe.assets {
                let storage_path = storage_relative_path(&asset.relative_path, mode, arch);
                let storage_key = storage_path.to_string_lossy().replace('\\', "/");
                let path = self.root.join(&storage_path);
                let metadata = tokio::fs::metadata(&path).await.ok();
                let modified = metadata
                    .as_ref()
                    .and_then(|entry| entry.modified().ok())
                    .and_then(|timestamp| timestamp.duration_since(UNIX_EPOCH).ok())
                    .map(|duration| duration.as_secs());
                let last_synced_at = manifest
                    .entry_for(&storage_key)
                    .map(|entry| entry.synced_at)
                    .or(modified);

                entries.push(CacheEntry {
                    distro_id: distro,
                    boot_mode: mode,
                    arch,
                    logical_name: asset.logical_name,
                    relative_path: asset.relative_path,
                    source_url: asset.source_url,
                    local_path: path.display().to_string(),
                    status: if metadata.is_some() {
                        CacheStatus::Cached
                    } else {
                        CacheStatus::Missing
                    },
                    last_synced_at,
                });
            }
        }

        debug!(%distro, asset_count = entries.len(), "cache status assembled");
        Ok(entries)
    }

    pub fn resolve(&self, relative_path: &str) -> PathBuf {
        self.resolve_for(relative_path, BootMode::Uefi, Architecture::X86_64)
    }

    pub fn resolve_for(
        &self,
        relative_path: &str,
        boot_mode: BootMode,
        arch: Architecture,
    ) -> PathBuf {
        self.root
            .join(storage_relative_path(relative_path, boot_mode, arch))
    }

    fn manifest_path(&self) -> PathBuf {
        self.root.join("manifest.json")
    }

    async fn load_manifest(&self) -> Result<CacheManifest, CacheError> {
        match tokio::fs::read(self.manifest_path()).await {
            Ok(payload) => Ok(serde_json::from_slice(&payload)?),
            Err(error) if error.kind() == ErrorKind::NotFound => Ok(CacheManifest::default()),
            Err(error) => Err(error.into()),
        }
    }

    async fn save_manifest(&self, manifest: &CacheManifest) -> Result<(), CacheError> {
        let path = self.manifest_path();
        let payload = serde_json::to_vec_pretty(manifest)?;
        let tmp_path = path.with_extension("json.tmp");
        tokio::fs::write(&tmp_path, payload).await?;
        tokio::fs::rename(tmp_path, path).await?;
        Ok(())
    }

    async fn download_and_store_asset(
        &self,
        path: &Path,
        source_url: &str,
    ) -> Result<(CacheStatus, u64, String), CacheError> {
        info!(
            source_url = %source_url,
            destination = %path.display(),
            "downloading cache asset"
        );
        let sha256 = self.downloader.download(source_url, path).await?;
        info!(
            destination = %path.display(),
            sha256 = %sha256,
            "cache asset download completed"
        );
        Ok((CacheStatus::Refreshed, now_unix(), sha256))
    }
}

fn now_unix() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .expect("system time after unix epoch")
        .as_secs()
}

async fn sha256_file(path: &Path) -> Result<String, CacheError> {
    let mut last_error = None;

    for command in [
        Sha256Command::Sha256sum,
        Sha256Command::Shasum,
        Sha256Command::Openssl,
    ] {
        debug!(command = %command.name(), path = %path.display(), "trying external sha256 command");
        match run_sha256_command(path, command).await {
            Ok(digest) => {
                debug!(command = %command.name(), path = %path.display(), "external sha256 command succeeded");
                return Ok(digest);
            }
            Err(CacheError::Io(error)) if error.kind() == ErrorKind::NotFound => {
                debug!(command = %command.name(), path = %path.display(), "sha256 command unavailable");
                last_error = Some(CacheError::Io(error));
            }
            Err(error) => {
                debug!(command = %command.name(), path = %path.display(), ?error, "sha256 command failed");
                last_error = Some(error);
            }
        }
    }

    Err(last_error.unwrap_or_else(|| {
        CacheError::Sha256Command("no usable sha256 command found in PATH".to_string())
    }))
}

async fn run_sha256_command(path: &Path, command: Sha256Command) -> Result<String, CacheError> {
    let output = match command {
        Sha256Command::Sha256sum => Command::new("sha256sum").arg(path).output().await?,
        Sha256Command::Shasum => {
            Command::new("shasum")
                .args(["-a", "256"])
                .arg(path)
                .output()
                .await?
        }
        Sha256Command::Openssl => {
            Command::new("openssl")
                .args(["dgst", "-sha256", "-r"])
                .arg(path)
                .output()
                .await?
        }
    };

    if !output.status.success() {
        let stderr = String::from_utf8_lossy(&output.stderr).trim().to_string();
        return Err(CacheError::Sha256Command(format!(
            "{} exited with {}: {}",
            command.name(),
            output.status,
            stderr
        )));
    }

    parse_sha256_stdout(&output.stdout, command)
}

fn parse_sha256_stdout(stdout: &[u8], command: Sha256Command) -> Result<String, CacheError> {
    let output = String::from_utf8_lossy(stdout);
    let token = output.split_whitespace().next().ok_or_else(|| {
        CacheError::Sha256Command(format!("{} returned empty stdout", command.name()))
    })?;

    if token.len() != 64 || !token.chars().all(|character| character.is_ascii_hexdigit()) {
        return Err(CacheError::Sha256Command(format!(
            "{} returned unexpected digest format: {}",
            command.name(),
            output.trim()
        )));
    }

    Ok(token.to_ascii_lowercase())
}

fn sha256_hex(bytes: &[u8]) -> String {
    let mut output = String::with_capacity(bytes.len() * 2);
    for byte in bytes {
        use std::fmt::Write as _;
        let _ = write!(&mut output, "{byte:02x}");
    }
    output
}

async fn file_modified_unix(path: &Path) -> Result<Option<u64>, CacheError> {
    let metadata = match tokio::fs::metadata(path).await {
        Ok(metadata) => metadata,
        Err(error) if error.kind() == ErrorKind::NotFound => return Ok(None),
        Err(error) => return Err(error.into()),
    };

    Ok(metadata
        .modified()
        .ok()
        .and_then(|timestamp| timestamp.duration_since(UNIX_EPOCH).ok())
        .map(|duration| duration.as_secs()))
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
struct CacheManifest {
    entries: Vec<ManifestEntry>,
}

impl CacheManifest {
    fn entry_for(&self, storage_path: &str) -> Option<&ManifestEntry> {
        self.entries
            .iter()
            .find(|entry| entry.storage_path == storage_path)
    }

    fn upsert(&mut self, manifest_entry: ManifestEntry) {
        if let Some(entry) = self
            .entries
            .iter_mut()
            .find(|entry| entry.storage_path == manifest_entry.storage_path)
        {
            *entry = manifest_entry;
        } else {
            self.entries.push(manifest_entry);
            self.entries
                .sort_by(|left, right| left.storage_path.cmp(&right.storage_path));
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
struct ManifestEntry {
    storage_path: String,
    source_url: String,
    sha256: String,
    synced_at: u64,
}

pub fn storage_relative_path(
    relative_path: &str,
    boot_mode: BootMode,
    arch: Architecture,
) -> PathBuf {
    let normalized = relative_path.trim_start_matches('/');
    if normalized.is_empty() {
        return PathBuf::new();
    }

    let path = Path::new(normalized);
    if boot_mode == BootMode::Bios {
        return path.components().collect();
    }

    let mut components = path.components();
    let Some(first) = components.next() else {
        return PathBuf::new();
    };
    let Some(second) = components.next() else {
        return path.components().collect();
    };

    let mut output = PathBuf::new();
    output.push(first.as_os_str());
    output.push(second.as_os_str());
    output.push(arch.to_string());
    for component in components {
        output.push(component.as_os_str());
    }
    output
}

#[derive(Debug, Error)]
pub enum CacheError {
    #[error(transparent)]
    Io(#[from] std::io::Error),
    #[error(transparent)]
    Recipe(#[from] boot_recipe::RecipeError),
    #[error(transparent)]
    Download(#[from] reqwest::Error),
    #[error(transparent)]
    Serde(#[from] serde_json::Error),
    #[error("sha256 command failed: {0}")]
    Sha256Command(String),
    #[error("multipart download failed: {0}")]
    Multipart(String),
}

impl Sha256Command {
    fn name(self) -> &'static str {
        match self {
            Self::Sha256sum => "sha256sum",
            Self::Shasum => "shasum",
            Self::Openssl => "openssl",
        }
    }
}

fn parse_content_range(headers: &HeaderMap) -> Option<(u64, u64, u64)> {
    let header = headers.get(CONTENT_RANGE)?.to_str().ok()?;
    let bytes = header.strip_prefix("bytes ")?;
    let (range, total) = bytes.split_once('/')?;
    let (start, end) = range.split_once('-')?;
    Some((start.parse().ok()?, end.parse().ok()?, total.parse().ok()?))
}

fn response_content_length(headers: &HeaderMap) -> Option<u64> {
    headers
        .get(CONTENT_LENGTH)
        .and_then(|value| value.to_str().ok())
        .and_then(|value| value.parse().ok())
}

fn split_byte_ranges(total_size: u64, part_count: usize) -> Vec<ByteRange> {
    let part_count = part_count.max(1);
    let part_count_u64 = u64::try_from(part_count).expect("part count fits in u64");
    let base_len = total_size / part_count_u64;
    let remainder = total_size % part_count_u64;
    let mut next_start = 0;
    let mut ranges = Vec::with_capacity(part_count);

    for index in 0..part_count {
        let extra = u64::from(index < usize::try_from(remainder).expect("remainder fits in usize"));
        let len = base_len + extra;
        let end_inclusive = next_start + len - 1;
        ranges.push(ByteRange {
            index,
            start: next_start,
            end_inclusive,
        });
        next_start = end_inclusive + 1;
    }

    ranges
}

fn multipart_part_path(destination: &Path, index: usize) -> PathBuf {
    let file_name = destination
        .file_name()
        .expect("destination file name")
        .to_string_lossy();
    destination.with_file_name(format!("{file_name}.part{index}.download"))
}

async fn download_part(
    client: Client,
    url: &str,
    range: ByteRange,
    part_path: &Path,
) -> Result<(), CacheError> {
    let mut response = client
        .get(url)
        .header(RANGE, range.header_value())
        .send()
        .await?;

    if response.status() != StatusCode::PARTIAL_CONTENT {
        return Err(CacheError::Multipart(format!(
            "expected 206 for range {} but got {}",
            range.header_value(),
            response.status()
        )));
    }

    match parse_content_range(response.headers()) {
        Some((start, end, _)) if start == range.start && end == range.end_inclusive => {}
        Some((start, end, _)) => {
            return Err(CacheError::Multipart(format!(
                "server returned content-range bytes {start}-{end} for requested {}",
                range.header_value()
            )));
        }
        None => {
            return Err(CacheError::Multipart(format!(
                "missing content-range header for range {}",
                range.header_value()
            )));
        }
    }

    let mut file = tokio::fs::File::create(part_path).await?;
    let mut written = 0u64;

    while let Some(chunk) = response.chunk().await? {
        written += u64::try_from(chunk.len()).expect("chunk len fits in u64");
        file.write_all(&chunk).await?;
    }

    file.flush().await?;

    if written != range.len() {
        return Err(CacheError::Multipart(format!(
            "range {} wrote {} bytes but expected {}",
            range.header_value(),
            written,
            range.len()
        )));
    }

    Ok(())
}

async fn merge_part_files(part_paths: &[PathBuf], tmp_path: &Path) -> Result<String, CacheError> {
    let mut output = tokio::fs::File::create(tmp_path).await?;
    let mut hasher = Sha256::new();
    let mut buffer = vec![0u8; COPY_BUFFER_SIZE_BYTES];

    for part_path in part_paths {
        let mut input = tokio::fs::File::open(part_path).await?;
        loop {
            let read = input.read(&mut buffer).await?;
            if read == 0 {
                break;
            }

            hasher.update(&buffer[..read]);
            output.write_all(&buffer[..read]).await?;
        }
        tokio::fs::remove_file(part_path).await?;
    }

    output.flush().await?;
    Ok(sha256_hex(hasher.finalize().as_slice()))
}

async fn cleanup_files(paths: &[PathBuf]) {
    for path in paths {
        match tokio::fs::remove_file(path).await {
            Ok(()) => {}
            Err(error) if error.kind() == ErrorKind::NotFound => {}
            Err(error) => debug!(path = %path.display(), ?error, "failed to clean up file"),
        }
    }
}

#[cfg(test)]
mod tests {
    use std::sync::{Arc, Mutex as StdMutex};

    use tokio::{
        io::{AsyncReadExt, AsyncWriteExt},
        net::TcpListener,
        task::JoinHandle,
    };

    use super::*;

    #[derive(Debug, Clone, PartialEq, Eq)]
    struct LoggedRequest {
        method: String,
        range: Option<String>,
        raw: String,
    }

    #[derive(Debug, Clone, Copy, PartialEq, Eq)]
    enum RangeBehavior {
        Supported,
        Ignored,
        Disabled,
    }

    struct TestServer {
        base_url: String,
        requests: Arc<StdMutex<Vec<LoggedRequest>>>,
        task: JoinHandle<()>,
    }

    impl TestServer {
        async fn start(payload: Vec<u8>, behavior: RangeBehavior) -> Self {
            let listener = TcpListener::bind("127.0.0.1:0")
                .await
                .expect("bind test server");
            let address = listener.local_addr().expect("listener addr");
            let requests = Arc::new(StdMutex::new(Vec::new()));
            let task_requests = requests.clone();
            let task = tokio::spawn(async move {
                loop {
                    let (mut stream, _) = match listener.accept().await {
                        Ok(connection) => connection,
                        Err(_) => break,
                    };
                    let payload = payload.clone();
                    let task_requests = task_requests.clone();
                    tokio::spawn(async move {
                        let mut buffer = vec![0u8; 4096];
                        let mut request = Vec::new();
                        loop {
                            let read = stream.read(&mut buffer).await.expect("read request");
                            if read == 0 {
                                return;
                            }
                            request.extend_from_slice(&buffer[..read]);
                            if request.windows(4).any(|window| window == b"\r\n\r\n") {
                                break;
                            }
                        }

                        let request_text = String::from_utf8(request).expect("request utf8");
                        let mut lines = request_text.lines();
                        let request_line = lines.next().expect("request line");
                        let method = request_line
                            .split_whitespace()
                            .next()
                            .expect("request method")
                            .to_string();
                        let range = lines.find_map(|line| {
                            let line = line.trim_end_matches('\r');
                            line.split_once(':').and_then(|(name, value)| {
                                name.eq_ignore_ascii_case("range")
                                    .then(|| value.trim().to_string())
                            })
                        });
                        task_requests
                            .lock()
                            .expect("requests lock")
                            .push(LoggedRequest {
                                method: method.clone(),
                                range: range.clone(),
                                raw: request_text.clone(),
                            });

                        let response =
                            build_response(&payload, behavior, &method, range.as_deref());
                        stream
                            .write_all(response.as_bytes())
                            .await
                            .expect("write headers");
                        if method != "HEAD" {
                            let body = build_body(&payload, behavior, range.as_deref());
                            stream.write_all(&body).await.expect("write body");
                        }
                    });
                }
            });

            Self {
                base_url: format!("http://{address}/asset.bin"),
                requests,
                task,
            }
        }

        fn requests(&self) -> Vec<LoggedRequest> {
            self.requests.lock().expect("requests lock").clone()
        }
    }

    impl Drop for TestServer {
        fn drop(&mut self) {
            self.task.abort();
        }
    }

    #[tokio::test]
    async fn multipart_downloads_when_server_supports_ranges() {
        let payload = b"abcdefghijklmnopqrstuvwxyz0123456789".repeat(4);
        let server = TestServer::start(payload.clone(), RangeBehavior::Supported).await;
        let tempdir = tempfile::tempdir().expect("tempdir");
        let destination = tempdir.path().join("asset.bin");
        let downloader = ReqwestDownloader {
            client: Client::new(),
            config: DownloadConfig {
                multipart_min_file_size_bytes: 16,
                multipart_target_part_size_bytes: 16,
                multipart_max_parts: 4,
            },
        };

        let sha256 = downloader
            .download(&server.base_url, &destination)
            .await
            .expect("download");

        assert_eq!(tokio::fs::read(&destination).await.expect("bytes"), payload);
        assert_eq!(sha256, expected_sha256(&payload));
        assert!(
            !tokio::fs::try_exists(destination.with_extension("download"))
                .await
                .expect("tmp exists"),
            "multipart merge should remove the final temp file",
        );
        for index in 0..4 {
            assert!(
                !tokio::fs::try_exists(multipart_part_path(&destination, index))
                    .await
                    .expect("part exists"),
                "multipart download should clean up part file {index}",
            );
        }

        let requests = server.requests();
        assert_eq!(
            requests
                .iter()
                .filter(|request| request.method == "HEAD")
                .count(),
            1
        );
        assert_eq!(
            requests
                .iter()
                .filter(|request| request.range.as_deref() == Some("bytes=0-0"))
                .count(),
            1,
            "probe request should verify partial-content support: {requests:?}",
        );
        assert_eq!(
            requests
                .iter()
                .filter(|request| request.method == "GET" && request.range.is_some())
                .count(),
            5,
            "multipart path should issue one probe plus four ranged part requests",
        );
        assert_eq!(
            requests
                .iter()
                .filter(|request| request.method == "GET" && request.range.is_none())
                .count(),
            0,
            "multipart success should not fall back to a plain GET",
        );
    }

    #[tokio::test]
    async fn falls_back_to_serial_download_when_range_is_not_honored() {
        let payload = b"fallback-payload".repeat(8);
        let server = TestServer::start(payload.clone(), RangeBehavior::Ignored).await;
        let tempdir = tempfile::tempdir().expect("tempdir");
        let destination = tempdir.path().join("asset.bin");
        let downloader = ReqwestDownloader {
            client: Client::new(),
            config: DownloadConfig {
                multipart_min_file_size_bytes: 16,
                multipart_target_part_size_bytes: 16,
                multipart_max_parts: 4,
            },
        };

        let sha256 = downloader
            .download(&server.base_url, &destination)
            .await
            .expect("download");

        assert_eq!(tokio::fs::read(&destination).await.expect("bytes"), payload);
        assert_eq!(sha256, expected_sha256(&payload));

        let requests = server.requests();
        assert_eq!(
            requests
                .iter()
                .filter(|request| request.method == "HEAD")
                .count(),
            1
        );
        assert_eq!(
            requests
                .iter()
                .filter(|request| request.range.as_deref() == Some("bytes=0-0"))
                .count(),
            1,
            "downloader should still probe range support before falling back: {requests:?}",
        );
        assert_eq!(
            requests
                .iter()
                .filter(|request| request.method == "GET" && request.range.is_none())
                .count(),
            1,
            "non-compliant server should fall back to a plain GET",
        );
    }

    #[test]
    fn multipart_part_files_keep_download_extension_for_smoke_progress() {
        let destination = Path::new("/tmp/live-server.iso");
        assert_eq!(
            multipart_part_path(destination, 2),
            Path::new("/tmp/live-server.iso.part2.download")
        );
    }

    #[tokio::test]
    async fn falls_back_to_serial_download_when_accept_ranges_is_missing() {
        let payload = b"plain-download".repeat(8);
        let server = TestServer::start(payload.clone(), RangeBehavior::Disabled).await;
        let tempdir = tempfile::tempdir().expect("tempdir");
        let destination = tempdir.path().join("asset.bin");
        let downloader = ReqwestDownloader {
            client: Client::new(),
            config: DownloadConfig {
                multipart_min_file_size_bytes: 16,
                multipart_target_part_size_bytes: 16,
                multipart_max_parts: 4,
            },
        };

        let sha256 = downloader
            .download(&server.base_url, &destination)
            .await
            .expect("download");

        assert_eq!(tokio::fs::read(&destination).await.expect("bytes"), payload);
        assert_eq!(sha256, expected_sha256(&payload));

        let requests = server.requests();
        assert_eq!(
            requests
                .iter()
                .filter(|request| request.method == "HEAD")
                .count(),
            1
        );
        assert_eq!(
            requests
                .iter()
                .filter(|request| request.range.as_deref() == Some("bytes=0-0"))
                .count(),
            1,
            "missing accept-ranges should still be verified with a range probe before fallback",
        );
        assert_eq!(
            requests
                .iter()
                .filter(|request| request.method == "GET" && request.range.is_none())
                .count(),
            1,
            "missing accept-ranges should use a plain GET",
        );
    }

    fn build_response(
        payload: &[u8],
        behavior: RangeBehavior,
        method: &str,
        range: Option<&str>,
    ) -> String {
        let total_size = payload.len();
        match (method, range, behavior) {
            ("HEAD", _, RangeBehavior::Supported | RangeBehavior::Ignored) => format!(
                "HTTP/1.1 200 OK\r\nContent-Length: {total_size}\r\nAccept-Ranges: bytes\r\nConnection: close\r\n\r\n"
            ),
            ("HEAD", _, RangeBehavior::Disabled) => format!(
                "HTTP/1.1 200 OK\r\nContent-Length: {total_size}\r\nConnection: close\r\n\r\n"
            ),
            ("GET", Some(range_header), RangeBehavior::Supported) => {
                let (start, end) = parse_range(range_header, total_size);
                let content_length = end - start + 1;
                format!(
                    "HTTP/1.1 206 Partial Content\r\nContent-Length: {content_length}\r\nContent-Range: bytes {start}-{end}/{total_size}\r\nAccept-Ranges: bytes\r\nConnection: close\r\n\r\n"
                )
            }
            ("GET", Some(_), RangeBehavior::Ignored | RangeBehavior::Disabled) => format!(
                "HTTP/1.1 200 OK\r\nContent-Length: {total_size}\r\nConnection: close\r\n\r\n"
            ),
            ("GET", None, _) => format!(
                "HTTP/1.1 200 OK\r\nContent-Length: {total_size}\r\nConnection: close\r\n\r\n"
            ),
            _ => panic!("unexpected request"),
        }
    }

    fn build_body(payload: &[u8], behavior: RangeBehavior, range: Option<&str>) -> Vec<u8> {
        match (range, behavior) {
            (Some(range_header), RangeBehavior::Supported) => {
                let (start, end) = parse_range(range_header, payload.len());
                payload[start..=end].to_vec()
            }
            _ => payload.to_vec(),
        }
    }

    fn parse_range(header: &str, total_size: usize) -> (usize, usize) {
        let bytes = header.strip_prefix("bytes=").expect("range prefix");
        let (start, end) = bytes.split_once('-').expect("range split");
        let start = start.parse::<usize>().expect("range start");
        let end = end.parse::<usize>().expect("range end");
        assert!(start <= end);
        assert!(end < total_size);
        (start, end)
    }

    fn expected_sha256(bytes: &[u8]) -> String {
        let mut hasher = Sha256::new();
        hasher.update(bytes);
        sha256_hex(hasher.finalize().as_slice())
    }
}
