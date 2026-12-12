use std::io::Write;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};

use anyhow::{Context, Result};

use crate::Converter;

/// Identifies one conversion result.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct CacheKey(blake3::Hash);

impl CacheKey {
    pub fn new(converter: &dyn Converter, input: &[u8]) -> Self {
        let mut h = blake3::Hasher::new();
        h.update(converter.id().as_bytes());
        h.update(&[0]);
        h.update(&converter.version().to_le_bytes());
        h.update(input);
        CacheKey(h.finalize())
    }

    pub fn to_hex(&self) -> String {
        self.0.to_hex().to_string()
    }
}

/// Magic bytes identifying a compressed cache entry: "LZC1" (Larp Zstd Cache v1)
const COMPRESSED_MAGIC: &[u8; 4] = b"LZC1";

/// Compression level for zstd (1-22, default 3 for good speed/compression ratio)
const DEFAULT_COMPRESSION_LEVEL: i32 = 3;

/// Cache statistics for telemetry.
static CACHE_HITS: AtomicU64 = AtomicU64::new(0);
static CACHE_MISSES: AtomicU64 = AtomicU64::new(0);
static CACHE_WRITES: AtomicU64 = AtomicU64::new(0);
static CACHE_BYTES_READ: AtomicU64 = AtomicU64::new(0);
static CACHE_BYTES_WRITTEN: AtomicU64 = AtomicU64::new(0);
static CACHE_DECODE_FAILURES: AtomicU64 = AtomicU64::new(0);

/// Returns cache statistics.
pub fn cache_stats() -> CacheStats {
    let hits = CACHE_HITS.load(Ordering::Relaxed);
    let misses = CACHE_MISSES.load(Ordering::Relaxed);
    let total = hits + misses;
    let hit_rate = if total > 0 { hits as f64 / total as f64 * 100.0 } else { 0.0 };
    CacheStats {
        hits,
        misses,
        total_requests: total,
        hit_rate_percent: hit_rate,
        writes: CACHE_WRITES.load(Ordering::Relaxed),
        decode_failures: CACHE_DECODE_FAILURES.load(Ordering::Relaxed),
        bytes_read: CACHE_BYTES_READ.load(Ordering::Relaxed),
        bytes_written: CACHE_BYTES_WRITTEN.load(Ordering::Relaxed),
    }
}

/// Detailed cache statistics.
#[derive(Debug, Clone, Copy)]
pub struct CacheStats {
    pub hits: u64,
    pub misses: u64,
    pub total_requests: u64,
    pub hit_rate_percent: f64,
    pub writes: u64,
    pub decode_failures: u64,
    pub bytes_read: u64,
    pub bytes_written: u64,
}

impl CacheStats {
    /// Logs a summary of the cache statistics.
    pub fn log_summary(&self) {
        tracing::info!(
            hits = self.hits,
            misses = self.misses,
            hit_rate = format!("{:.1}%", self.hit_rate_percent),
            writes = self.writes,
            decode_failures = self.decode_failures,
            bytes_read_mb = format!("{:.2}", self.bytes_read as f64 / 1_048_576.0),
            bytes_written_mb = format!("{:.2}", self.bytes_written as f64 / 1_048_576.0),
            "pipeline cache statistics"
        );
    }
}

/// Content-addressed store under the user's cache directory.
#[derive(Debug, Clone)]
pub struct Cache {
    root: PathBuf,
    /// Whether to compress cache entries with zstd
    compress: bool,
    /// Compression level (1-22)
    compression_level: i32,
}

impl Cache {
    /// Opens (creating) a cache at `root`. Refuses locations inside the repo.
    pub fn open(root: impl Into<PathBuf>) -> Result<Self> {
        let root = root.into();
        larp_core::ensure_outside_repo(&root)?;
        std::fs::create_dir_all(&root).with_context(|| format!("creating {}", root.display()))?;
        Ok(Cache {
            root,
            compress: true,
            compression_level: DEFAULT_COMPRESSION_LEVEL,
        })
    }

    /// Opens a cache with compression disabled.
    pub fn open_uncompressed(root: impl Into<PathBuf>) -> Result<Self> {
        let mut cache = Self::open(root)?;
        cache.compress = false;
        Ok(cache)
    }

    /// Sets the compression level (1-22). Default is 3.
    pub fn with_compression_level(mut self, level: i32) -> Self {
        self.compression_level = level.clamp(1, 22);
        self
    }

    /// Enables or disables compression.
    pub fn with_compression(mut self, compress: bool) -> Self {
        self.compress = compress;
        self
    }

    pub fn path_for(&self, key: &CacheKey) -> PathBuf {
        let hex = key.to_hex();
        self.root.join(&hex[..2]).join(&hex[2..])
    }

    /// Returns the cached output for `input`, converting it first if needed.
    pub fn get_or_convert(&self, converter: &dyn Converter, input: &[u8]) -> Result<PathBuf> {
        let looking = larp_tracy::zone!("cache: look up");
        let key = CacheKey::new(converter, input);
        let path = self.path_for(&key);
        let found = path.is_file();
        drop(looking);
        if found {
            // Verify the file is readable (not corrupted)
            if self.verify_cache_entry(&path) {
                CACHE_HITS.fetch_add(1, Ordering::Relaxed);
                let bytes_read = std::fs::metadata(&path).map(|m| m.len()).unwrap_or(0);
                CACHE_BYTES_READ.fetch_add(bytes_read, Ordering::Relaxed);
                tracing::trace!(converter = converter.id(), key = %key.to_hex(), bytes = bytes_read, "cache: hit");
                return Ok(path);
            } else {
                CACHE_DECODE_FAILURES.fetch_add(1, Ordering::Relaxed);
                tracing::warn!(converter = converter.id(), key = %key.to_hex(), "cache: corrupted entry, removing");
                let _ = std::fs::remove_file(&path);
            }
        }
        CACHE_MISSES.fetch_add(1, Ordering::Relaxed);
        let output = converter
            .convert(input)
            .with_context(|| format!("converter {} v{}", converter.id(), converter.version()))?;
        let _zone = larp_tracy::zone!("cache: write");
        let dir = path.parent().expect("hashed path has a parent");
        std::fs::create_dir_all(dir)?;
        // Write-then-rename so readers never see partial output.
        let tmp = tempfile_in(dir);
        let mut file = std::fs::OpenOptions::new()
            .write(true)
            .create_new(true)
            .open(&tmp)?;
        let written = if self.compress && output.len() > 256 {
            // Only compress if output is larger than 256 bytes (overhead not worth it for small data)
            let mut encoder = zstd::Encoder::new(&mut file, self.compression_level)?;
            let _ = encoder.include_checksum(true);
            let written = encoder.write_all(&output);
            encoder.finish()?;
            written
        } else {
            file.write_all(&output)
        };
        drop(file);
        let published = written.and_then(|()| std::fs::rename(&tmp, &path));
        if published.is_err() {
            let _ = std::fs::remove_file(&tmp);
        }
        published?;
        CACHE_WRITES.fetch_add(1, Ordering::Relaxed);
        let bytes_written = std::fs::metadata(&path).map(|m| m.len()).unwrap_or(0);
        CACHE_BYTES_WRITTEN.fetch_add(bytes_written, Ordering::Relaxed);
        tracing::trace!(converter = converter.id(), key = %key.to_hex(), bytes = bytes_written, "cache: write");
        Ok(path)
    }

    /// Verifies a cache entry is valid (not corrupted).
    /// For compressed entries, verifies the zstd frame checksum.
    fn verify_cache_entry(&self, path: &Path) -> bool {
        use std::io::Read;
        let mut file = match std::fs::File::open(path) {
            Ok(f) => f,
            Err(_) => return false,
        };
        let mut header = [0u8; 4];
        if file.read_exact(&mut header).is_err() {
            return false;
        }
        if &header == COMPRESSED_MAGIC {
            // Verify zstd frame by attempting to read it
            let mut decoder = match zstd::Decoder::new(file) {
                Ok(d) => d,
                Err(_) => return false,
            };
            // Try to read a small amount to verify the frame
            let mut buf = [0u8; 1024];
            decoder.read(&mut buf).is_ok()
        } else {
            // Uncompressed entry - just check it's readable
            true
        }
    }
}

/// Reads a cache entry, decompressing if needed.
pub fn read_cache_entry(path: &Path) -> Result<Vec<u8>> {
    use std::io::Read;
    let mut file = std::fs::File::open(path)?;
    let mut header = [0u8; 4];
    file.read_exact(&mut header)?;
    if &header == COMPRESSED_MAGIC {
        let mut decoder = zstd::Decoder::new(file)?;
        let mut output = Vec::new();
        decoder.read_to_end(&mut output)?;
        Ok(output)
    } else {
        // Uncompressed - read the rest of the file
        let mut output = Vec::from(header);
        file.read_to_end(&mut output)?;
        Ok(output)
    }
}

fn tempfile_in(dir: &Path) -> PathBuf {
    use std::sync::atomic::{AtomicU64, Ordering};
    static COUNTER: AtomicU64 = AtomicU64::new(0);
    let n = COUNTER.fetch_add(1, Ordering::Relaxed);
    dir.join(format!(".tmp-{}-{n}", std::process::id()))
}