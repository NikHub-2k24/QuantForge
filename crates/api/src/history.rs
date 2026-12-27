//! Fixed local worker commands. Browser inputs never become shell commands.
use super::*;
use std::{
    io::Write,
    process::{Command, Stdio},
};

fn worker(script: &str, args: &[&str], input: Value) -> Result<Vec<u8>, Error> {
    let python = if Path::new(".venv/bin/python").exists() {
        ".venv/bin/python"
    } else {
        "python"
    };
    let mut child = Command::new(python)
        .arg(script)
        .args(args)
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .spawn()?;
    if !input.is_null() {
        child
            .stdin
            .take()
            .unwrap()
            .write_all(input.to_string().as_bytes())?;
    }
    let result = child.wait_with_output()?;
    if !result.status.success() {
        return Err("Worker unavailable".into());
    }
    Ok(result.stdout)
}

async fn request(
    s: Arc<Research>,
    job: impl FnOnce() -> Result<Vec<u8>, Error> + Send + 'static,
) -> Result<Body, Failure> {
    let permit = s
        .slots
        .clone()
        .try_acquire_owned()
        .map_err(|_| (StatusCode::TOO_MANY_REQUESTS, "Busy, retry shortly".into()))?;
    tokio::task::spawn_blocking(move || {
        let _permit = permit;
        job()
    })
    .await
    .ok()
    .and_then(Result::ok)
    .map(|v| (JSON, v.into()))
    .ok_or((
        StatusCode::SERVICE_UNAVAILABLE,
        "Worker failed. Check server logs and data availability.".into(),
    ))
}
pub async fn list(State(s): State<Arc<Research>>) -> Result<Body, Failure> {
    request(s, || {
        worker("scripts/history.py", &["catalog"], Value::Null)
    })
    .await
}
pub async fn candles(
    State(s): State<Arc<Research>>,
    Json(input): Json<Value>,
) -> Result<Body, Failure> {
    if !input.is_object() || input.to_string().len() > 2048 {
        return Err((StatusCode::BAD_REQUEST, "Invalid parameters".into()));
    }
    request(s, move || worker("scripts/candles.py", &[], input)).await
}
pub async fn save(
    State(s): State<Arc<Research>>,
    Json(pair): Json<String>,
) -> Result<Body, Failure> {
    if !PAIRS.contains(&pair.as_str()) || std::env::var("QF_LIVE").as_deref() == Ok("0") {
        return Err((StatusCode::BAD_REQUEST, "Unavailable market".into()));
    }
    request(s, move || {
        let output = worker(
            "scripts/recorder.py",
            &["--once", "--seconds", "15", &pair[..3]],
            Value::Null,
        )?;
        let data = String::from_utf8(output)?;
        let digest = data.split_whitespace().last().ok_or("Missing digest")?;
        Ok(json!({"digest":digest}).to_string().into_bytes())
    })
    .await
}
pub fn sessions() -> Vec<Value> {
    let mut result = Vec::new();
    if let Ok(entries) = std::fs::read_dir("data/sessions") {
        for e in entries.flatten() {
            if e.file_name().len() != 64 {
                continue;
            }
            if let Ok(bytes) = std::fs::read(e.path().join("session.json"))
                && let Ok(info) = serde_json::from_slice::<Value>(&bytes)
            {
                result.push(info)
            }
        }
    }
    result.sort_by_key(|v| std::cmp::Reverse(v["first"].as_i64()));
    result
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Import {
    provider: String,
    asset: String,
    period: String,
}

pub async fn import(
    State(s): State<Arc<Research>>,
    Json(p): Json<Import>,
) -> Result<Body, Failure> {
    static WRITER: std::sync::Mutex<()> = std::sync::Mutex::new(());
    let valid = match p.provider.as_str() {
        "kraken" => matches!(p.period.as_str(), "4h" | "1d"),
        "binance" => {
            p.period.len() == 7
                && p.period.as_bytes()[4] == b'-'
                && p.period
                    .chars()
                    .enumerate()
                    .all(|(i, c)| i == 4 || c.is_ascii_digit())
                && matches!(p.period[5..].parse::<u8>(), Ok(1..=12))
        }
        _ => false,
    };
    if !matches!(p.asset.as_str(), "BTC" | "ETH" | "SOL")
        || !valid
        || std::env::var("QF_LIVE").as_deref() == Ok("0")
    {
        return Err((
            StatusCode::BAD_REQUEST,
            "Invalid or disabled history import".into(),
        ));
    }
    request(s, move || {
        let _lock = WRITER.try_lock().map_err(|_| "Import already active")?;
        worker(
            "scripts/history.py",
            &[&p.provider, &p.asset, &p.period],
            Value::Null,
        )?;
        Ok(json!({"imported":true}).to_string().into_bytes())
    })
    .await
}
