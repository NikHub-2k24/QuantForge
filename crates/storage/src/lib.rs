//! Deterministic local event persistence with SHA-256 integrity verification.
//!
//! Milestone 1 persists canonical events as versioned JSONL (`schema_version: 1`)
//! preserving exact decimal string encodings and provenance tags, paired with a
//! `.sha256` sidecar digest. Dataset directories stream the same bytes from Parquet.

pub mod dataset;
use chrono::Utc;
use quantforge_market_data::{EventSource, MarketEvent};
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use std::fs::{self, File};
use std::io::{BufRead, BufReader, BufWriter, Read, Write};
use std::path::{Path, PathBuf};
use thiserror::Error;

pub const EVENT_LOG_SCHEMA_VERSION: u32 = 1;

/// Metadata header written as the first line of every QuantForge JSONL event log.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct EventLogHeader {
    pub record_type: String,
    pub schema_version: u32,
    pub symbol: String,
    pub source: EventSource,
    pub is_synthetic: bool,
    pub created_at_ns: i64,
}

impl EventLogHeader {
    pub fn new(symbol: impl Into<String>, source: EventSource, created_at_ns: i64) -> Self {
        Self {
            record_type: "header".to_string(),
            schema_version: EVENT_LOG_SCHEMA_VERSION,
            symbol: symbol.into(),
            source,
            is_synthetic: source.is_synthetic(),
            created_at_ns,
        }
    }
}

/// Errors produced when writing or reading persisted event logs.
#[derive(Debug, Error)]
pub enum StorageError {
    #[error("dataset: {0}")]
    Dataset(String),
    #[error("invalid header or inconsistent symbol/source at line {0}")]
    Metadata(usize),
    #[error("event stream has not reached verified EOF")]
    Incomplete,
    #[error("I/O error on {path}: {source}")]
    Io {
        path: PathBuf,
        #[source]
        source: std::io::Error,
    },
    #[error("JSON serialization/deserialization error on line {line}: {source}")]
    Json {
        line: usize,
        #[source]
        source: serde_json::Error,
    },
    #[error("record exceeds 4 MiB at line {0}")]
    Oversized(usize),
    #[error("missing event log header")]
    MissingHeader,
    #[error("unsupported schema version {0}")]
    UnsupportedSchemaVersion(u32),
    #[error("SHA-256 integrity mismatch for {path}: expected {expected}, computed {computed}")]
    ChecksumMismatch {
        path: PathBuf,
        expected: String,
        computed: String,
    },
}

/// Streaming writer that records canonical events as JSONL while computing a SHA-256 digest.
pub struct EventWriter {
    path: PathBuf,
    writer: BufWriter<File>,
    hasher: Sha256,
    event_count: usize,
}

impl EventWriter {
    /// Creates `path` (and parent directories if needed) and writes the versioned header.
    pub fn create(
        path: impl AsRef<Path>,
        symbol: impl Into<String>,
        source: EventSource,
        created_at_ns: Option<i64>,
    ) -> Result<Self, StorageError> {
        let path = path.as_ref().to_path_buf();
        if let Some(parent) = path.parent()
            && !parent.as_os_str().is_empty()
        {
            fs::create_dir_all(parent).map_err(|source| StorageError::Io {
                path: parent.to_path_buf(),
                source,
            })?;
        }
        let file = File::create(&path).map_err(|source| StorageError::Io {
            path: path.clone(),
            source,
        })?;
        let mut writer = BufWriter::new(file);
        let mut hasher = Sha256::new();

        let ts = created_at_ns.unwrap_or_else(|| Utc::now().timestamp_nanos_opt().unwrap_or(0));
        let header = EventLogHeader::new(symbol, source, ts);
        let mut line = serde_json::to_string(&header)
            .map_err(|source| StorageError::Json { line: 1, source })?;
        line.push('\n');
        writer
            .write_all(line.as_bytes())
            .map_err(|source| StorageError::Io {
                path: path.clone(),
                source,
            })?;
        hasher.update(line.as_bytes());

        Ok(Self {
            path,
            writer,
            hasher,
            event_count: 0,
        })
    }

    /// Appends a single canonical [`MarketEvent`] line.
    pub fn write_event(&mut self, event: &MarketEvent) -> Result<(), StorageError> {
        let line_no = self.event_count + 2;
        let mut line = serde_json::to_string(event).map_err(|source| StorageError::Json {
            line: line_no,
            source,
        })?;
        line.push('\n');
        self.writer
            .write_all(line.as_bytes())
            .map_err(|source| StorageError::Io {
                path: self.path.clone(),
                source,
            })?;
        self.hasher.update(line.as_bytes());
        self.event_count += 1;
        Ok(())
    }

    /// Flushes buffered data, writes `<path>.sha256` sidecar, and returns `(event_count, sha256_hex)`.
    pub fn finish(mut self) -> Result<(usize, String), StorageError> {
        self.writer.flush().map_err(|source| StorageError::Io {
            path: self.path.clone(),
            source,
        })?;
        let digest = self.hasher.finalize();
        let hex = format!("{digest:x}");
        let sidecar = sha256_sidecar_path(&self.path);
        let file_name = self
            .path
            .file_name()
            .and_then(|s| s.to_str())
            .unwrap_or("events.jsonl");
        fs::write(&sidecar, format!("{hex}  {file_name}\n")).map_err(|source| {
            StorageError::Io {
                path: sidecar,
                source,
            }
        })?;
        Ok((self.event_count, hex))
    }
}

/// Convenience helper to write a complete event slice atomically-style with sidecar digest.
pub fn write_events_jsonl(
    path: impl AsRef<Path>,
    symbol: &str,
    source: EventSource,
    events: &[MarketEvent],
    created_at_ns: Option<i64>,
) -> Result<String, StorageError> {
    let mut writer = EventWriter::create(path, symbol, source, created_at_ns)?;
    for ev in events {
        writer.write_event(ev)?;
    }
    let (_, hex) = writer.finish()?;
    Ok(hex)
}

/// Reads an event log, validating schema version and optional `.sha256` sidecar digest.
pub fn read_events_jsonl(
    path: impl AsRef<Path>,
    verify_sha256: bool,
) -> Result<(EventLogHeader, Vec<MarketEvent>, String), StorageError> {
    let mut reader = EventReader::open(path, verify_sha256)?;
    let events = reader.by_ref().collect::<Result<Vec<_>, _>>()?;
    let digest = reader.digest()?.to_owned();
    Ok((reader.header, events, digest))
}

/// One-record-at-a-time reader. Exhaust the iterator before trusting results.
pub struct EventReader {
    header: EventLogHeader,
    path: PathBuf,
    reader: BufReader<Box<dyn std::io::Read + Send>>,
    dataset_digest: Option<String>,
    hasher: Sha256,
    line: String,
    line_no: usize,
    verify_sha256: bool,
    require_sidecar: bool,
    done: bool,
    digest: Option<String>,
}

const MAX_LINE: u64 = 4 * 1024 * 1024;
impl EventReader {
    pub fn header(&self) -> &EventLogHeader {
        &self.header
    }
    pub fn digest(&self) -> Result<&str, StorageError> {
        self.digest.as_deref().ok_or(StorageError::Incomplete)
    }
    pub fn open(path: impl AsRef<Path>, verify_sha256: bool) -> Result<Self, StorageError> {
        let path = path.as_ref().to_path_buf();
        let mut dataset_digest = None;
        let source: Box<dyn std::io::Read + Send> = if path.is_dir() {
            let stream = dataset::DatasetStream::open(&path)
                .map_err(|e| StorageError::Dataset(e.to_string()))?;
            dataset_digest = Some(stream.expected.clone());
            Box::new(stream)
        } else {
            Box::new(File::open(&path).map_err(|source| StorageError::Io {
                path: path.clone(),
                source,
            })?)
        };
        let mut reader = BufReader::new(source);
        let mut hasher = Sha256::new();
        let mut line = String::new();

        // Header line
        let read = reader
            .by_ref()
            .take(MAX_LINE + 1)
            .read_line(&mut line)
            .map_err(|source| StorageError::Io {
                path: path.clone(),
                source,
            })?;
        if read as u64 > MAX_LINE {
            return Err(StorageError::Oversized(1));
        }
        if read == 0 {
            return Err(StorageError::MissingHeader);
        }
        hasher.update(line.as_bytes());
        let header: EventLogHeader =
            serde_json::from_str(&line).map_err(|source| StorageError::Json { line: 1, source })?;
        if header.schema_version != EVENT_LOG_SCHEMA_VERSION {
            return Err(StorageError::UnsupportedSchemaVersion(
                header.schema_version,
            ));
        }

        if header.record_type != "header"
            || header.symbol.is_empty()
            || header.is_synthetic != header.source.is_synthetic()
        {
            return Err(StorageError::Metadata(1));
        }
        Ok(Self {
            header,
            path,
            reader,
            dataset_digest,
            hasher,
            line,
            line_no: 1,
            verify_sha256,
            require_sidecar: false,
            done: false,
            digest: None,
        })
    }
    /// Require a digest from a finalized recording, including at end of stream.
    pub fn open_strict(path: impl AsRef<Path>) -> Result<Self, StorageError> {
        let mut reader = Self::open(path, true)?;
        reader.require_sidecar = true;
        Ok(reader)
    }
    fn read_next(&mut self) -> Result<Option<MarketEvent>, StorageError> {
        loop {
            self.line.clear();
            let n = self
                .reader
                .by_ref()
                .take(MAX_LINE + 1)
                .read_line(&mut self.line)
                .map_err(|source| StorageError::Io {
                    path: self.path.clone(),
                    source,
                })?;
            if n as u64 > MAX_LINE {
                return Err(StorageError::Oversized(self.line_no + 1));
            }
            if n == 0 {
                break;
            }
            self.line_no += 1;
            self.hasher.update(self.line.as_bytes());
            if self.line.trim().is_empty() {
                continue;
            }
            let ev: MarketEvent =
                serde_json::from_str(&self.line).map_err(|source| StorageError::Json {
                    line: self.line_no,
                    source,
                })?;
            if ev.source != self.header.source || ev.symbol != self.header.symbol {
                return Err(StorageError::Metadata(self.line_no));
            }
            return Ok(Some(ev));
        }
        let path = self.path.clone();
        let computed = format!("{:x}", self.hasher.clone().finalize());
        if let Some(expected) = &self.dataset_digest {
            if *expected != computed {
                return Err(StorageError::ChecksumMismatch {
                    path,
                    expected: expected.clone(),
                    computed,
                });
            }
        } else if self.verify_sha256 {
            let sidecar = sha256_sidecar_path(&path);
            if self.require_sidecar
                || sidecar.try_exists().map_err(|source| StorageError::Io {
                    path: sidecar.clone(),
                    source,
                })?
            {
                let content = fs::read_to_string(&sidecar).map_err(|source| StorageError::Io {
                    path: sidecar.clone(),
                    source,
                })?;
                let expected = content
                    .split_whitespace()
                    .next()
                    .unwrap_or("")
                    .to_lowercase();
                if expected != computed {
                    return Err(StorageError::ChecksumMismatch {
                        path,
                        expected,
                        computed,
                    });
                }
            }
        }

        self.digest = Some(computed);
        Ok(None)
    }
}

impl Iterator for EventReader {
    type Item = Result<MarketEvent, StorageError>;
    fn next(&mut self) -> Option<Self::Item> {
        if self.done {
            return None;
        }
        let result = self.read_next().transpose();
        self.done = !matches!(result, Some(Ok(_)));
        result
    }
}

/// Computes the `.sha256` sidecar path for a given event log file.
pub fn sha256_sidecar_path(path: &Path) -> PathBuf {
    let mut s = path.as_os_str().to_os_string();
    s.push(".sha256");
    PathBuf::from(s)
}

/// Writes pretty JSON report to `path`, creating parent directories as needed.
pub fn write_json_file<T: Serialize>(
    path: impl AsRef<Path>,
    value: &T,
) -> Result<(), StorageError> {
    let path = path.as_ref().to_path_buf();
    if let Some(parent) = path.parent()
        && !parent.as_os_str().is_empty()
    {
        fs::create_dir_all(parent).map_err(|source| StorageError::Io {
            path: parent.to_path_buf(),
            source,
        })?;
    }
    let json = serde_json::to_string_pretty(value)
        .map_err(|source| StorageError::Json { line: 0, source })?;
    fs::write(&path, format!("{json}\n")).map_err(|source| StorageError::Io { path, source })
}

/// Writes raw CSV/text content to `path`, creating parent directories as needed.
pub fn write_text_file(path: impl AsRef<Path>, content: &str) -> Result<(), StorageError> {
    let path = path.as_ref().to_path_buf();
    if let Some(parent) = path.parent()
        && !parent.as_os_str().is_empty()
    {
        fs::create_dir_all(parent).map_err(|source| StorageError::Io {
            path: parent.to_path_buf(),
            source,
        })?;
    }
    fs::write(&path, content).map_err(|source| StorageError::Io { path, source })
}

#[cfg(test)]
mod tests {
    use super::*;
    use quantforge_market_data::{SyntheticFixtureConfig, generate_synthetic_btcusd_events};

    #[test]
    fn roundtrips_jsonl_with_exact_decimal_scale_and_sha256() {
        let cfg = SyntheticFixtureConfig {
            steps: 10,
            ..Default::default()
        };
        let events = generate_synthetic_btcusd_events(&cfg);
        let path = std::env::temp_dir().join("quantforge_storage_roundtrip.jsonl");
        let digest = write_events_jsonl(
            &path,
            "BTC/USD",
            EventSource::SyntheticFixture,
            &events,
            Some(100),
        )
        .unwrap();
        let (header, loaded, read_digest) = read_events_jsonl(&path, true).unwrap();
        assert_eq!(header.schema_version, EVENT_LOG_SCHEMA_VERSION);
        assert!(header.is_synthetic);
        assert_eq!(digest, read_digest);
        assert_eq!(loaded, events);

        // Tamper detection
        let mut raw = fs::read_to_string(&path).unwrap();
        raw.push(' ');
        fs::write(&path, raw).unwrap();
        let err = read_events_jsonl(&path, true).unwrap_err();
        assert!(matches!(err, StorageError::ChecksumMismatch { .. }));

        let _ = fs::remove_file(&path);
        let _ = fs::remove_file(sha256_sidecar_path(&path));
    }
}
