use pyo3::{exceptions::PyValueError, prelude::*};
use quantforge_backtester::{
    BacktestConfig, BuyAndHoldStrategy, MovingAverageCrossoverStrategy, Strategy, run_after_prefix,
};
use quantforge_event_engine::MarketView;
use quantforge_execution_simulator::{Order, OrderRequest};
use quantforge_portfolio::Portfolio;
use quantforge_storage::EventReader;
use rust_decimal::Decimal;
use serde_json::json;
use std::{collections::BTreeMap, path::PathBuf};

fn invalid(err: impl std::fmt::Display) -> PyErr {
    PyValueError::new_err(err.to_string())
}

struct Callback {
    function: Py<PyAny>,
    name: String,
    params: BTreeMap<String, String>,
    error: Option<PyErr>,
}

impl Strategy for Callback {
    fn name(&self) -> &str {
        &self.name
    }
    fn parameters(&self) -> BTreeMap<String, String> {
        self.params.clone()
    }
    fn on_event(&mut self, _: &MarketView<'_>, _: &Portfolio) -> Vec<OrderRequest> {
        vec![]
    }
    fn decide(
        &mut self,
        v: &MarketView<'_>,
        p: &Portfolio,
        orders: &[Order],
    ) -> Result<(Vec<u64>, Vec<OrderRequest>), String> {
        let state = json!({"seq":v.seq,"time_ns":v.sim_time_ns,"symbol":v.symbol,
            "receipt_ns":v.event.local_receipt_ts_ns,"exchange_ns":v.event.exchange_ts_ns,"synthetic":v.is_synthetic(),
            "event":v.event.payload,"bids":v.orderbook.top_bids(v.orderbook.depth()),
            "asks":v.orderbook.top_asks(v.orderbook.depth()),"open_orders":orders,
            "cash":p.cash_usd(),"position":p.position_qty(),"equity":p.current_equity(),
            "last_trade":v.last_trade,"fees":p.total_fees_paid_usd()});
        let response = Python::attach(|py| {
            self.function
                .call1(py, (state.to_string(),))?
                .extract::<String>(py)
        })
        .map_err(|e| {
            self.error = Some(e);
            "Python callback failed".to_string()
        })?;
        serde_json::from_str(&response).map_err(|e| format!("invalid decision at {}: {e}", v.seq))
    }
}

#[pyfunction]
fn defaults() -> PyResult<String> {
    serde_json::to_string(&BacktestConfig::default()).map_err(invalid)
}

#[pyfunction]
fn splits(events: usize, train: usize, test: usize) -> PyResult<String> {
    if train == 0 || test == 0 || train > events || test > events - train {
        return Err(invalid("invalid walk-forward sizes"));
    }
    serde_json::to_string(&quantforge_risk::generate_walk_forward_splits(
        events, train, test,
    ))
    .map_err(invalid)
}

#[pyfunction]
fn describe(path: PathBuf) -> PyResult<String> {
    let mut r = EventReader::open_strict(path).map_err(invalid)?;
    let mut count = 0usize;
    for event in &mut r {
        event.map_err(invalid)?;
        count += 1;
    }
    Ok(
        json!({"header":r.header(),"events":count,"sha256":r.digest().map_err(invalid)?})
            .to_string(),
    )
}

fn execute<S: Strategy>(
    mut reader: EventReader,
    cfg: &BacktestConfig,
    s: &mut S,
    start: usize,
    end: Option<usize>,
) -> PyResult<String> {
    let mut out = run_after_prefix(
        reader.by_ref().take(end.unwrap_or(usize::MAX)),
        cfg,
        s,
        0,
        start,
    )
    .map_err(invalid)?;
    let stop = out.report.replay_stats.total_events;
    if stop <= start || end.is_some_and(|n| stop != n) {
        return Err(invalid("window outside dataset"));
    }
    // Verify the whole source, never delivering suffix events to the strategy.
    for event in &mut reader {
        event.map_err(invalid)?;
    }
    out.report.input_sha256 = Some(reader.digest().map_err(invalid)?.into());
    serde_json::to_string(&(out.report, out.equity_curve, start, stop)).map_err(invalid)
}

#[pyfunction]
#[pyo3(signature=(path,config,name,params,start=0,end=None,callback=None))]
#[allow(clippy::too_many_arguments)]
fn run(
    py: Python<'_>,
    path: PathBuf,
    config: &str,
    name: String,
    params: BTreeMap<String, String>,
    start: usize,
    end: Option<usize>,
    callback: Option<Py<PyAny>>,
) -> PyResult<String> {
    let reader = EventReader::open_strict(path).map_err(invalid)?;
    let mut cfg: BacktestConfig = serde_json::from_str(config).map_err(invalid)?;
    cfg.strict_book_validation = true;
    cfg.symbol = reader.header().symbol.clone();
    if end.is_some_and(|stop| stop <= start) {
        return Err(invalid("empty or reversed window"));
    }
    if let Some(function) = callback {
        let mut strategy = Callback {
            function,
            name,
            params,
            error: None,
        };
        let result = execute(reader, &cfg, &mut strategy, start, end);
        return match strategy.error {
            Some(err) => Err(err),
            None => result,
        };
    }
    let get = |key: &str| {
        params
            .get(key)
            .ok_or_else(|| invalid(format!("missing {key}")))
    };
    let allocation = Decimal::from_str_exact(get("allocation_fraction")?).map_err(invalid)?;
    if !(Decimal::ZERO..=Decimal::ONE).contains(&allocation) {
        return Err(invalid("allocation must be in [0,1]"));
    }
    match name.as_str() {
        "buy-and-hold" => py.detach(move || {
            execute(
                reader,
                &cfg,
                &mut BuyAndHoldStrategy::new(allocation),
                start,
                end,
            )
        }),
        "ma-cross" => {
            let fast = get("fast_window")?.parse::<usize>().map_err(invalid)?;
            let slow = get("slow_window")?.parse::<usize>().map_err(invalid)?;
            let cooldown = get("cooldown_events")?.parse::<usize>().map_err(invalid)?;
            if fast == 0 || fast >= slow || slow > 1_000_000 {
                return Err(invalid("require 0 < fast < slow <= 1000000"));
            }
            py.detach(move || {
                execute(
                    reader,
                    &cfg,
                    &mut MovingAverageCrossoverStrategy::new(fast, slow, allocation, cooldown),
                    start,
                    end,
                )
            })
        }
        _ => Err(invalid("unknown strategy")),
    }
}

#[pymodule]
fn _native(m: &Bound<'_, PyModule>) -> PyResult<()> {
    m.add("__version__", super::VERSION)?;
    m.add_function(wrap_pyfunction!(defaults, m)?)?;
    m.add_function(wrap_pyfunction!(describe, m)?)?;
    m.add_function(wrap_pyfunction!(splits, m)?)?;
    m.add_function(wrap_pyfunction!(run, m)?)?;
    Ok(())
}
