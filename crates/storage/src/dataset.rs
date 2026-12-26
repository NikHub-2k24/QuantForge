//! Immutable, receipt-date partitioned Parquet datasets. The raw UTF-8 event
//! column is authoritative for replay and preserves the original decimal scale.
use super::{EventReader, EventSource, MarketEvent, sha256_sidecar_path};
use anyhow::{Context, Result, ensure};
use chrono::DateTime;
use parquet::{
    basic::Compression,
    data_type::{ByteArray, ByteArrayType, Int64Type},
    file::{
        properties::WriterProperties,
        reader::{FileReader, SerializedFileReader},
        writer::SerializedFileWriter,
    },
    record::{RowAccessor, reader::RowIter},
    schema::parser::parse_message_type,
};
use quantforge_market_data::{EventPayload, TradeSide};
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use std::{
    fs::{self, File},
    io::{self, BufWriter, Cursor, Read, Seek, Write},
    path::{Path, PathBuf},
    sync::Arc,
};
use tempfile::{NamedTempFile, tempdir_in};

const SCHEMA: &str = "message events {
    REQUIRED INT64 seq;
    REQUIRED INT64 receipt_ns;
    OPTIONAL INT64 exchange_ns;
    REQUIRED BYTE_ARRAY kind (UTF8);
    OPTIONAL BYTE_ARRAY trade_price (UTF8);
    OPTIONAL BYTE_ARRAY trade_qty (UTF8);
    OPTIONAL BYTE_ARRAY trade_side (UTF8);
    REQUIRED BYTE_ARRAY event_json (UTF8);
}";
const MANIFEST: &str = "manifest.json";
const MAX_MANIFEST: u64 = 32 * 1024 * 1024;

#[derive(Serialize, Deserialize, Debug)]
pub struct Manifest {
    pub version: u32,
    pub writer_version: String,
    pub header_json: String,
    pub input_sha256: String,
    pub depth: usize,
    pub rows: u64,
    pub batch_bytes: usize,
    pub parts: Vec<Part>,
}
#[derive(Serialize, Deserialize, Debug)]
pub struct Part {
    pub path: String,
    pub sha256: String,
    pub first_seq: u64,
    pub rows: u64,
    pub bytes: u64,
}

fn hash(file: &mut File) -> Result<String> {
    let mut digest = Sha256::new();
    io::copy(file, &mut digest)?;
    file.rewind()?;
    Ok(format!("{:x}", digest.finalize()))
}

fn parent(path: &Path) -> &Path {
    path.parent()
        .filter(|p| !p.as_os_str().is_empty())
        .unwrap_or(Path::new("."))
}

fn kind(payload: &EventPayload) -> &'static str {
    match payload {
        EventPayload::BookSnapshot { .. } => "book_snapshot",
        EventPayload::BookUpdate { .. } => "book_update",
        EventPayload::Trade(_) => "trade",
        EventPayload::BookInvalidated { .. } => "book_invalidated",
        EventPayload::ConnectionStatus { .. } => "connection_status",
        EventPayload::SystemStatus { .. } => "system_status",
    }
}

#[derive(Default)]
struct Batch {
    seq: Vec<i64>,
    receipt: Vec<i64>,
    exchange: Vec<i64>,
    exchange_def: Vec<i16>,
    kinds: Vec<ByteArray>,
    prices: Vec<ByteArray>,
    quantities: Vec<ByteArray>,
    sides: Vec<ByteArray>,
    trade_def: Vec<i16>,
    raw: Vec<ByteArray>,
    bytes: usize,
}

impl Batch {
    fn push(&mut self, event: MarketEvent, line: &str) -> Result<()> {
        self.seq.push(event.seq.try_into()?);
        self.receipt.push(event.local_receipt_ts_ns);
        self.exchange_def
            .push(i16::from(event.exchange_ts_ns.is_some()));
        self.exchange.extend(event.exchange_ts_ns);
        self.kinds.push(kind(&event.payload).into());
        if let EventPayload::Trade(t) = event.payload {
            self.trade_def.push(1);
            self.prices.push(t.price.to_string().as_str().into());
            self.quantities.push(t.qty.to_string().as_str().into());
            self.sides.push(
                match t.side {
                    TradeSide::Buy => "buy",
                    TradeSide::Sell => "sell",
                }
                .into(),
            );
        } else {
            self.trade_def.push(0);
        }
        self.bytes += line.len();
        self.raw.push(line.into());
        Ok(())
    }

    fn flush(&mut self, root: &Path, partition: &str, parts: &mut Vec<Part>) -> Result<()> {
        if self.seq.is_empty() {
            return Ok(());
        }
        let name = format!("{partition}/part-{:08}.parquet", parts.len());
        let path = root.join(&name);
        fs::create_dir_all(parent(&path))?;
        let props = WriterProperties::builder()
            .set_compression(Compression::SNAPPY)
            .set_dictionary_enabled(false)
            .build();
        let mut writer = SerializedFileWriter::new(
            File::create_new(&path)?,
            Arc::new(parse_message_type(SCHEMA)?),
            Arc::new(props),
        )?;
        let mut group = writer.next_row_group()?;
        macro_rules! column {
            ($ty:ty,$values:expr,$defs:expr) => {{
                let mut col = group.next_column()?.context("missing Parquet column")?;
                col.typed::<$ty>().write_batch($values, $defs, None)?;
                col.close()?;
            }};
        }
        column!(Int64Type, &self.seq, None);
        column!(Int64Type, &self.receipt, None);
        column!(Int64Type, &self.exchange, Some(&self.exchange_def));
        column!(ByteArrayType, &self.kinds, None);
        for values in [&self.prices, &self.quantities, &self.sides] {
            column!(ByteArrayType, values, Some(&self.trade_def));
        }
        column!(ByteArrayType, &self.raw, None);
        group.close()?;
        writer.close()?;
        let mut file = File::open(path)?;
        parts.push(Part {
            path: name,
            sha256: hash(&mut file)?,
            bytes: file.metadata()?.len(),
            first_seq: self.seq[0] as u64,
            rows: self.seq.len() as u64,
        });
        *self = Self::default();
        Ok(())
    }
}

/// Convert a strictly prevalidated log. Bind the write pass to that same digest.
pub fn export(
    input: &Path,
    output: &Path,
    depth: usize,
    batch_mib: usize,
    expected: &str,
) -> Result<Manifest> {
    ensure!(
        input.is_file() && !output.try_exists()?,
        "expected JSONL input and unused dataset path"
    );
    ensure!((1..=256).contains(&batch_mib), "batch MiB must be 1..256");
    fs::create_dir_all(parent(output))?;
    let stage = tempdir_in(parent(output))?;
    let mut reader = EventReader::open_strict(input)?;
    let symbol = &reader.header().symbol;
    ensure!(
        symbol.len() <= 96
            && symbol
                .bytes()
                .all(|b| b.is_ascii_alphanumeric() || b"/_.-".contains(&b)),
        "invalid partition symbol"
    );
    let venue = match reader.header().source {
        EventSource::SyntheticFixture => "synthetic",
        EventSource::KrakenSpotWsV2 => "kraken",
    };
    let prefix = format!("venue={venue}/instrument={}", symbol.replace('/', "%2F"));
    let mut manifest = Manifest {
        version: 1,
        writer_version: env!("CARGO_PKG_VERSION").into(),
        header_json: reader.line.clone(),
        input_sha256: expected.to_owned(),
        depth,
        rows: 0,
        batch_bytes: batch_mib * 1024 * 1024,
        parts: vec![],
    };
    let mut batch = Batch::default();
    let mut partition = String::new();
    let mut last_day = None;
    while let Some(event) = reader.next() {
        let event = event?;
        ensure!(
            reader.line_no as u64 == manifest.rows + 2 && event.seq == manifest.rows + 1,
            "expected contiguous canonical JSONL"
        );
        let day = event.local_receipt_ts_ns.div_euclid(86_400_000_000_000);
        ensure!(
            reader.line.len() <= manifest.batch_bytes,
            "event exceeds batch size"
        );
        if last_day != Some(day)
            || batch.bytes + reader.line.len() > manifest.batch_bytes
            || batch.seq.len() >= 65536
        {
            batch.flush(stage.path(), &partition, &mut manifest.parts)?;
            partition = format!(
                "{prefix}/date={}",
                DateTime::from_timestamp_nanos(event.local_receipt_ts_ns).date_naive()
            );
            last_day = Some(day);
        }
        batch.push(event, &reader.line)?;
        manifest.rows += 1;
    }
    ensure!(
        reader.line_no as u64 == manifest.rows + 1
            && manifest.rows > 0
            && reader.digest()? == expected,
        "empty, changed or noncanonical log"
    );
    batch.flush(stage.path(), &partition, &mut manifest.parts)?;
    let bytes = serde_json::to_vec_pretty(&manifest)?;
    ensure!(bytes.len() as u64 <= MAX_MANIFEST, "manifest too large");
    fs::write(stage.path().join(MANIFEST), &bytes)?;
    fs::write(
        stage.path().join("manifest.sha256"),
        format!("{:x}\n", Sha256::digest(&bytes)),
    )?;
    // Verify the decoded bytes before publishing the directory.
    let mut stream = DatasetStream::open(stage.path())?;
    let mut digest = Sha256::new();
    io::copy(&mut stream, &mut digest)?;
    drop(stream);
    ensure!(
        format!("{:x}", digest.finalize()) == expected,
        "Parquet round-trip mismatch"
    );
    ensure!(!output.try_exists()?, "output already exists");
    fs::rename(stage.path(), output)?;
    Ok(manifest)
}

pub(super) struct DatasetStream {
    root: PathBuf,
    pub(super) expected: String,
    parts: std::vec::IntoIter<Part>,
    rows: Option<RowIter<'static>>,
    line: Cursor<Vec<u8>>,
    remaining: u64,
}

impl DatasetStream {
    pub(super) fn open(root: &Path) -> Result<Self> {
        let file = File::open(root.join(MANIFEST))?;
        ensure!(file.metadata()?.len() <= MAX_MANIFEST, "manifest too large");
        let bytes = fs::read(root.join(MANIFEST))?;
        let checksum = fs::read_to_string(root.join("manifest.sha256"))?;
        ensure!(
            format!("{:x}", Sha256::digest(&bytes)) == checksum.trim(),
            "manifest digest mismatch"
        );
        let m: Manifest = serde_json::from_slice(&bytes)?;
        ensure!(
            m.version == 1 && m.rows > 0 && m.header_json.ends_with('\n'),
            "invalid dataset version or header"
        );
        let mut rows = 0u64;
        for part in &m.parts {
            ensure!(
                part.rows > 0 && part.rows <= 65536 && rows.checked_add(1) == Some(part.first_seq),
                "invalid part sequence"
            );
            rows = rows.checked_add(part.rows).context("row overflow")?;
        }
        ensure!(rows == m.rows, "manifest count mismatch");
        Ok(Self {
            root: root.canonicalize()?,
            expected: m.input_sha256,
            parts: m.parts.into_iter(),
            rows: None,
            line: Cursor::new(m.header_json.into_bytes()),
            remaining: 0,
        })
    }

    fn refill(&mut self) -> Result<bool> {
        loop {
            if let Some(row) = self.rows.as_mut().and_then(Iterator::next) {
                let row = row?;
                let line = row.get_string(0)?;
                ensure!(
                    !line.is_empty() && self.remaining > 0,
                    "invalid dataset row"
                );
                self.remaining -= 1;
                self.line = Cursor::new(line.as_bytes().to_vec());
                return Ok(true);
            }
            ensure!(self.remaining == 0, "short Parquet partition");
            let Some(part) = self.parts.next() else {
                return Ok(false);
            };
            let path = self.root.join(&part.path).canonicalize()?;
            ensure!(
                path.starts_with(&self.root) && path.is_file(),
                "invalid partition path"
            );
            let mut file = File::open(path)?;
            ensure!(
                file.metadata()?.len() == part.bytes && hash(&mut file)? == part.sha256,
                "partition digest mismatch: {}",
                part.path
            );
            let reader = SerializedFileReader::new(file)?;
            ensure!(
                reader.metadata().file_metadata().num_rows() == part.rows as i64,
                "partition count mismatch"
            );
            let projection =
                parse_message_type("message events { REQUIRED BYTE_ARRAY event_json (UTF8); }")?;
            self.rows = Some(
                reader
                    .into_iter()
                    .project(Some(projection))?
                    .with_batch_size(128),
            );
            self.remaining = part.rows;
        }
    }
}

impl Read for DatasetStream {
    fn read(&mut self, buf: &mut [u8]) -> io::Result<usize> {
        if buf.is_empty() {
            return Ok(0);
        }
        let n = self.line.read(buf)?;
        if n > 0 || !self.refill().map_err(io::Error::other)? {
            return Ok(n);
        }
        self.line.read(buf)
    }
}

/// Recover original bytes without overwriting existing logs or sidecars.
pub fn restore(root: &Path, output: &Path) -> Result<String> {
    let sidecar = sha256_sidecar_path(output);
    ensure!(
        !output.try_exists()? && !sidecar.try_exists()?,
        "output exists"
    );
    fs::create_dir_all(parent(output))?;
    let mut stream = DatasetStream::open(root)?;
    let mut tmp = NamedTempFile::new_in(parent(output))?;
    {
        let mut writer = BufWriter::new(tmp.as_file_mut());
        io::copy(&mut stream, &mut writer)?;
        writer.flush()?;
    }
    tmp.as_file_mut().rewind()?;
    ensure!(
        hash(tmp.as_file_mut())? == stream.expected,
        "restored digest mismatch"
    );
    let mut digest = NamedTempFile::new_in(parent(output))?;
    writeln!(
        digest,
        "{}  {}",
        stream.expected,
        output
            .file_name()
            .context("missing filename")?
            .to_string_lossy()
    )?;
    tmp.persist_noclobber(output)?;
    digest.persist_noclobber(sidecar)?;
    Ok(stream.expected)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{read_events_jsonl, write_events_jsonl};
    use quantforge_market_data::{SyntheticFixtureConfig, generate_synthetic_btcusd_events};

    #[test]
    fn regression_across_midnight_restores_original_order() -> Result<()> {
        let tmp = tempfile::tempdir()?;
        let log = tmp.path().join("source.jsonl");
        let dataset = tmp.path().join("dataset");
        let restored = tmp.path().join("restored.jsonl");
        let mut events = generate_synthetic_btcusd_events(&SyntheticFixtureConfig {
            steps: 3,
            ..Default::default()
        });
        events[1].local_receipt_ts_ns += 86_400_000_000_000;
        let digest = write_events_jsonl(
            &log,
            "BTC/USD",
            EventSource::SyntheticFixture,
            &events,
            Some(0),
        )?;
        let m = export(&log, &dataset, 10, 1, &digest)?;
        assert_eq!(m.parts.len(), 3);
        assert!(m.parts[1].path.contains("date=2026-01-02"));
        assert_eq!(read_events_jsonl(&dataset, true)?.1, events);
        assert_eq!(restore(&dataset, &restored)?, digest);
        assert_eq!(fs::read(&log)?, fs::read(&restored)?);
        assert!(restore(&dataset, &restored).is_err());
        assert!(export(&log, &dataset, 10, 1, &digest).is_err());
        fs::remove_file(dataset.join(&m.parts[1].path))?;
        assert!(read_events_jsonl(&dataset, false).is_err());
        Ok(())
    }

    #[test]
    fn failed_conversion_never_publishes_a_partial_dataset() -> Result<()> {
        let tmp = tempfile::tempdir()?;
        let log = tmp.path().join("source.jsonl");
        let dataset = tmp.path().join("dataset");
        let events = generate_synthetic_btcusd_events(&SyntheticFixtureConfig {
            steps: 5,
            ..Default::default()
        });
        let digest = write_events_jsonl(
            &log,
            "BTC/USD",
            EventSource::SyntheticFixture,
            &events,
            Some(0),
        )?;
        assert!(export(&log, &dataset, 10, 0, &digest).is_err());
        assert!(export(&log, &dataset, 10, 1, "wrong").is_err());
        fs::remove_file(sha256_sidecar_path(&log))?;
        assert!(export(&log, &dataset, 10, 1, &digest).is_err());
        assert!(!dataset.exists());
        Ok(())
    }

    #[test]
    fn modified_partition_fails_before_any_corrupted_rows_are_exposed() -> Result<()> {
        let tmp = tempfile::tempdir()?;
        let log = tmp.path().join("source.jsonl");
        let dataset = tmp.path().join("dataset");
        let events = generate_synthetic_btcusd_events(&SyntheticFixtureConfig {
            steps: 5,
            ..Default::default()
        });
        let digest = write_events_jsonl(
            &log,
            "BTC/USD",
            EventSource::SyntheticFixture,
            &events,
            Some(0),
        )?;
        let m = export(&log, &dataset, 10, 1, &digest)?;
        let path = dataset.join(&m.parts[0].path);
        let mut data = fs::read(&path)?;
        data[10] ^= 1;
        fs::write(path, data)?;
        let mut reader = EventReader::open_strict(&dataset)?;
        assert!(reader.next().unwrap().is_err());
        assert!(reader.next().is_none() && reader.digest().is_err());
        let restored = tmp.path().join("invalid.jsonl");
        assert!(restore(&dataset, &restored).is_err() && !restored.exists());
        fs::write(dataset.join(MANIFEST), b"{}")?;
        assert!(EventReader::open_strict(dataset).is_err());
        Ok(())
    }
}
