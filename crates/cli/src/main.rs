use anyhow::{Context, Result, bail};
use clap::{Parser, Subcommand, ValueEnum};
use quantforge_backtester::{
    BacktestConfig, BuyAndHoldStrategy, MovingAverageCrossoverStrategy, equity_curve_to_csv,
    run_backtest_stream,
};
use quantforge_event_engine::{EventHandler, MarketView, ReplayConfig, ReplayEngine};
use quantforge_market_data::{
    EventSource, KrakenRecorder, KrakenRecorderConfig, SyntheticFixtureConfig,
    generate_synthetic_btcusd_events,
};
use quantforge_storage::{
    EventReader, EventWriter, write_events_jsonl, write_json_file, write_text_file,
};
use rust_decimal::Decimal;
use std::path::PathBuf;
use std::time::Duration;
use tracing_subscriber::EnvFilter;

#[derive(Parser)]
#[command(
    name = "quantforge",
    version,
    about = "QuantForge — public crypto market data recorder, deterministic replay engine, and backtester (NO live trading)."
)]
struct Cli {
    #[command(subcommand)]
    command: Commands,
}

#[derive(Clone, Copy, ValueEnum)]
enum StrategyArg {
    BuyAndHold,
    MaCross,
}

#[derive(Subcommand)]
enum Commands {
    /// Validate a canonical JSONL log and write an immutable Parquet dataset.
    Pack {
        #[arg(long)]
        input: PathBuf,
        #[arg(long)]
        output: PathBuf,
        #[arg(long, default_value_t = 10)]
        depth: usize,
        /// Maximum raw event bytes per partition file in MiB.
        #[arg(long,default_value_t=8,value_parser=clap::value_parser!(u16).range(1..=256))]
        batch_mib: u16,
    },
    /// Reconstruct the exact source JSONL and its SHA-256 sidecar.
    Unpack {
        #[arg(long)]
        input: PathBuf,
        #[arg(long)]
        output: PathBuf,
    },
    /// Measure a daily price or equity series without simulating trades.
    DailyRisk {
        #[arg(long)]
        input: PathBuf,
    },
    /// Record live read-only public Spot WebSocket v2 data from Kraken.
    Record {
        #[arg(long, default_value = "BTC/USD")]
        symbol: String,
        #[arg(long, default_value_t = 10)]
        depth: usize,
        #[arg(long, default_value_t = 15)]
        duration_secs: u64,
        #[arg(long)]
        max_events: Option<usize>,
        #[arg(long, default_value = "data/kraken_btcusd.jsonl")]
        output: PathBuf,
    },
    /// Generate a clearly labeled offline synthetic BTC/USD fixture with valid Kraken CRC32 checksums.
    GenerateFixture {
        #[arg(long, default_value = "fixtures/synthetic_btcusd.jsonl")]
        output: PathBuf,
        #[arg(long, default_value_t = 42)]
        seed: u64,
        #[arg(long, default_value_t = 10)]
        depth: usize,
        #[arg(long, default_value_t = 400)]
        steps: usize,
        #[arg(long)]
        inject_bad_checksum_at: Option<usize>,
    },
    /// Validate and inspect an event log (SHA-256 sidecar + CRC32 book integrity + timestamps).
    Inspect {
        #[arg(long)]
        input: PathBuf,
        #[arg(long, default_value_t = 10)]
        depth: usize,
        #[arg(long, default_value_t = false)]
        strict: bool,
    },
    /// Deterministically replay an event log, simulate a strategy, and write report + equity curve.
    Replay {
        #[arg(long)]
        input: PathBuf,
        #[arg(long, value_enum, default_value_t = StrategyArg::MaCross)]
        strategy: StrategyArg,
        #[arg(long, default_value = "data/reports")]
        output_dir: PathBuf,
        #[arg(long, default_value_t = 10)]
        depth: usize,
        #[arg(long, default_value = "100000")]
        initial_cash: Decimal,
        #[arg(long, default_value_t = 50)]
        latency_ms: i64,
        /// Maximum market buy premium above the submission ask in basis points.
        #[arg(long, default_value = "100")]
        buy_protection_bps: Decimal,
        #[arg(long, default_value = "16")]
        maker_fee_bps: Decimal,
        /// JSON instrument constraints and optional simulated fee tiers and impact.
        #[arg(long)]
        venue: Option<PathBuf>,
        #[arg(long, default_value = "26")]
        taker_fee_bps: Decimal,
        #[arg(long, default_value_t = true)]
        verify_determinism: bool,
        /// Abort before storing more than this many events worth of report state.
        #[arg(long)]
        max_events: Option<usize>,
        /// Wall-clock multiplier (0 = unpaced, 1 = real time).
        #[arg(long, default_value_t = 0)]
        speed: u32,
    },
}

struct NoopHandler;
impl EventHandler for NoopHandler {
    type Error = std::convert::Infallible;
    fn on_market_event(&mut self, _view: &MarketView<'_>) -> Result<(), Self::Error> {
        Ok(())
    }
}

#[tokio::main]
async fn main() -> Result<()> {
    tracing_subscriber::fmt()
        .with_env_filter(
            EnvFilter::try_from_default_env().unwrap_or_else(|_| EnvFilter::new("info")),
        )
        .init();

    let cli = Cli::parse();
    match cli.command {
        Commands::Pack {
            input,
            output,
            depth,
            batch_mib,
        } => {
            let mut log = EventReader::open_strict(&input)?;
            let engine = ReplayEngine::new(ReplayConfig {
                symbol: log.header().symbol.clone(),
                depth,
                strict_book_validation: true,
            })?;
            engine.replay_stream(&mut log, &mut NoopHandler, 0)?;
            let m = quantforge_storage::dataset::export(
                &input,
                &output,
                depth,
                batch_mib.into(),
                log.digest()?,
            )?;
            println!(
                "Packed {} events into {} files, source SHA-256 {}",
                m.rows,
                m.parts.len(),
                m.input_sha256
            );
        }
        Commands::Unpack { input, output } => {
            println!(
                "Restored SHA-256 {}",
                quantforge_storage::dataset::restore(&input, &output)?
            );
        }
        Commands::DailyRisk { input } => {
            let rows: Vec<(chrono::NaiveDate, String)> =
                serde_json::from_reader(std::fs::File::open(input)?)?;
            let closes = rows
                .into_iter()
                .map(|(day, value)| Ok((day, Decimal::from_str_exact(&value)?)))
                .collect::<Result<Vec<_>>>()?;
            if closes.len() < 2
                || closes
                    .windows(2)
                    .any(|pair| pair[0].0.succ_opt() != Some(pair[1].0))
            {
                bail!("expected contiguous increasing calendar dates");
            }
            let values = closes.iter().map(|(_, v)| *v).collect::<Vec<_>>();
            let metrics = quantforge_risk::DailyRisk::from_daily_closes(&values)
                .context("expected positive daily values")?;
            println!("{}", serde_json::to_string_pretty(&metrics)?);
        }
        Commands::Record {
            symbol,
            depth,
            duration_secs,
            max_events,
            output,
        } => {
            let recorder = KrakenRecorder::new(KrakenRecorderConfig {
                symbol: symbol.clone(),
                depth,
                duration: Duration::from_secs(duration_secs),
                max_events,
                ..Default::default()
            })
            .context("invalid recorder configuration")?;

            let mut writer =
                EventWriter::create(&output, &symbol, EventSource::KrakenSpotWsV2, None)
                    .context("failed creating event writer")?;
            let stats = tokio::select! {
                result = recorder.record(|event| {
                    writer.write_event(event)?;
                    Ok(())
                }) => Some(result.context("recording failed")?),
                signal = tokio::signal::ctrl_c() => {
                    signal?;
                    None
                }
            };
            let (written, sha256) = writer.finish().context("failed finalizing event log")?;
            println!(
                "Recorded {written} events from {} to {} (sha256={sha256})",
                EventSource::KrakenSpotWsV2.label(),
                output.display()
            );
            if let Some(stats) = stats {
                println!("{stats:?}");
                if stats.book_snapshots == 0 {
                    bail!("no validated book snapshot received during recording");
                }
            }
        }
        Commands::GenerateFixture {
            output,
            seed,
            depth,
            steps,
            inject_bad_checksum_at,
        } => {
            let cfg = SyntheticFixtureConfig {
                seed,
                depth,
                steps,
                inject_bad_checksum_at,
                ..Default::default()
            };
            let events = generate_synthetic_btcusd_events(&cfg);
            let sha256 = write_events_jsonl(
                &output,
                &cfg.symbol,
                EventSource::SyntheticFixture,
                &events,
                Some(cfg.start_ts_ns),
            )?;
            println!(
                "Generated {} {} events at {} (sha256={sha256})",
                events.len(),
                EventSource::SyntheticFixture.label(),
                output.display()
            );
        }
        Commands::Inspect {
            input,
            depth,
            strict,
        } => {
            let mut events = if strict {
                EventReader::open_strict(&input)?
            } else {
                EventReader::open(&input, true)?
            };
            let header = events.header().clone();
            let engine = ReplayEngine::new(ReplayConfig {
                symbol: header.symbol.clone(),
                depth,
                strict_book_validation: strict,
            })?;
            let mut h = NoopHandler;
            let stats = engine.replay_stream(&mut events, &mut h, 0)?;
            let sha256 = events.digest()?;
            println!("File:        {}", input.display());
            println!("SHA-256:     {sha256} (verified if sidecar present)");
            println!(
                "Source:      {} (is_synthetic={})",
                header.source.label(),
                header.is_synthetic
            );
            println!("Symbol:      {}", header.symbol);
            println!(
                "Events:      {} (observed={}, synthetic={})",
                stats.total_events, stats.observed_events, stats.synthetic_events
            );
            println!("Snapshots:   {}", stats.book_snapshots);
            println!("Updates:     {}", stats.book_updates);
            println!("Trades:      {}", stats.trades);
            println!("Checksum err:{}", stats.checksum_failures);
            println!("Invalidated: {}", stats.book_invalidations);
            println!("TS regress:  {}", stats.exchange_ts_regressions);
        }
        Commands::Replay {
            input,
            strategy,
            output_dir,
            depth,
            initial_cash,
            latency_ms,
            buy_protection_bps,
            maker_fee_bps,
            venue,
            taker_fee_bps,
            verify_determinism,
            max_events,
            speed,
        } => {
            let mut events = EventReader::open_strict(&input)?;
            let header = events.header().clone();
            let mut cfg = BacktestConfig {
                symbol: header.symbol.clone(),
                book_depth: depth,
                buy_protection_bps,
                strict_book_validation: true,
                ..Default::default()
            };
            cfg.portfolio.initial_cash_usd = initial_cash;
            if latency_ms < 0 || maker_fee_bps < Decimal::ZERO || taker_fee_bps < Decimal::ZERO {
                bail!("latency and fees must be nonnegative");
            }
            cfg.execution.latency_ns = latency_ms
                .checked_mul(1_000_000)
                .context("latency too large")?;
            if let Some(path) = venue {
                let input = std::fs::File::open(&path)
                    .with_context(|| format!("opening {}", path.display()))?;
                cfg.execution.venue =
                    Some(serde_json::from_reader(input).context("invalid venue JSON")?);
            }
            cfg.execution.maker_fee_bps = maker_fee_bps;
            cfg.execution.taker_fee_bps = taker_fee_bps;

            let run = |reader: &mut EventReader, pace| -> Result<_> {
                let limited = reader
                    .by_ref()
                    .enumerate()
                    .map(|(index, event)| -> Result<_> {
                        if max_events.is_some_and(|limit| index >= limit) {
                            bail!("replay event budget exceeded");
                        }
                        Ok(event?)
                    });
                let mut result = match strategy {
                    StrategyArg::BuyAndHold => run_backtest_stream(
                        limited,
                        &cfg,
                        &mut BuyAndHoldStrategy::default(),
                        pace,
                    )?,
                    StrategyArg::MaCross => run_backtest_stream(
                        limited,
                        &cfg,
                        &mut MovingAverageCrossoverStrategy::default(),
                        pace,
                    )?,
                };
                result.report.input_sha256 = Some(reader.digest()?.to_owned());
                Ok(result)
            };
            let outcome = run(&mut events, speed)?;
            let sha256 = events.digest()?;
            let csv = equity_curve_to_csv(&outcome.equity_curve, outcome.report.is_synthetic_data);
            drop(outcome.equity_curve);
            if verify_determinism {
                let mut repeat = EventReader::open_strict(&input)?;
                let second = run(&mut repeat, 0)?;
                if sha256 != repeat.digest()?
                    || serde_json::to_vec_pretty(&outcome.report)?
                        != serde_json::to_vec_pretty(&second.report)?
                    || csv
                        != equity_curve_to_csv(
                            &second.equity_curve,
                            second.report.is_synthetic_data,
                        )
                {
                    bail!("determinism verification FAILED: repeated replay diverged");
                }
            }

            let report_path =
                output_dir.join(format!("{}_report.json", outcome.report.strategy_name));
            let equity_path =
                output_dir.join(format!("{}_equity_curve.csv", outcome.report.strategy_name));
            write_json_file(&report_path, &outcome.report)?;

            write_text_file(&equity_path, &csv)?;

            println!("Data source: {}", outcome.report.data_source_notice);
            println!("Input SHA256:{sha256}");
            println!("Strategy:    {}", outcome.report.strategy_name);
            println!(
                "Events:      {} (snapshots={}, updates={}, trades={}, checksum_err={})",
                outcome.report.replay_stats.total_events,
                outcome.report.replay_stats.book_snapshots,
                outcome.report.replay_stats.book_updates,
                outcome.report.replay_stats.trades,
                outcome.report.replay_stats.checksum_failures,
            );
            println!(
                "Fills:       {} simulated (partial={}, maker={}, taker={})",
                outcome.report.execution_summary.total_fills,
                outcome.report.execution_summary.partial_fills,
                outcome.report.execution_summary.maker_fills,
                outcome.report.execution_summary.taker_fills,
            );
            println!(
                "Equity:      {} -> {} ({:.4}%)",
                outcome.report.metrics.initial_equity_usd,
                outcome.report.metrics.final_equity_usd.round_dp(4),
                outcome.report.metrics.total_return_pct.round_dp(4),
            );
            println!(
                "Fees paid:   {}",
                outcome.report.metrics.total_fees_paid_usd.round_dp(4)
            );
            println!(
                "Max DD:      {} ({}%)",
                outcome.report.metrics.max_drawdown_abs_usd.round_dp(4),
                outcome.report.metrics.max_drawdown_pct.round_dp(4),
            );
            println!(
                "Determinism: {}",
                if verify_determinism {
                    "VERIFIED (byte-for-byte)"
                } else {
                    "skipped"
                }
            );
            println!("Wrote:       {}", report_path.display());
            println!("Wrote:       {}", equity_path.display());
        }
    }
    Ok(())
}
