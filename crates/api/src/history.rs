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
        .stderr(Stdio::null())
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
        "Worker failed. Check dependencies and data availability.".into(),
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

// Only one disposable guest at a time, independent of the replay worker budget.
static LAB: std::sync::Mutex<Option<String>> = std::sync::Mutex::new(None);

fn enabled() -> bool {
    cfg!(all(target_os = "linux", target_arch = "x86_64"))
        && std::env::var("QF_LAB").as_deref() == Ok("1")
}

pub async fn status(State(s): State<Arc<Research>>) -> Json<Value> {
    let Ok(permit) = s.slots.clone().try_acquire_owned() else {
        return Json(json!({"enabled":false}));
    };
    let ready = enabled()
        && tokio::task::spawn_blocking(move || {
            let _permit = permit;
            worker("scripts/lab_runner.py", &["--probe"], Value::Null).is_ok()
        })
        .await
        .unwrap_or(false);
    Json(json!({"enabled":ready}))
}

pub async fn cancel(Json(token): Json<String>) -> Result<Json<Value>, Failure> {
    let active = LAB.lock().unwrap();
    if active.as_ref() != Some(&token) {
        return Err((
            StatusCode::NOT_FOUND,
            "Run has ended or is not active".into(),
        ));
    }
    std::fs::write(Path::new("data/lab").join(token), b"cancel").map_err(|_| {
        (
            StatusCode::INTERNAL_SERVER_ERROR,
            "Unable to signal runner".into(),
        )
    })?;
    Ok(Json(json!({"requested":true})))
}

struct Active(String);
impl Drop for Active {
    fn drop(&mut self) {
        let mut active = LAB.lock().unwrap();
        let _ = std::fs::remove_file(Path::new("data/lab").join(&self.0));
        *active = None;
    }
}

pub async fn lab(
    State(s): State<Arc<Research>>,
    Json(mut p): Json<Value>,
) -> Result<Body, Failure> {
    if !enabled() {
        return Err((
            StatusCode::FORBIDDEN,
            "Isolated execution is disabled".into(),
        ));
    }
    let token = p["token"].as_str().unwrap_or_default().to_owned();
    if token.len() != 32
        || !token.bytes().all(|c| c.is_ascii_hexdigit())
        || p.to_string().len() > 65536
        || !p["config"].is_object()
        || (p["mode"] == "book" && (p["from"].as_i64().is_none() || p["to"].as_i64().is_none()))
        || !matches!(p["mode"].as_str(), Some("book" | "candle"))
    {
        return Err((StatusCode::BAD_REQUEST, "Invalid run configuration".into()));
    }
    let state = s.clone();
    request(s, move || {
        std::fs::create_dir_all("data/lab")?;
        {
            let mut active = LAB.lock().unwrap();
            if active.is_some() {
                return Ok(json!({"error":"Another strategy is running."})
                    .to_string()
                    .into_bytes());
            }
            *active = Some(token.clone());
        }
        let _active = Active(token);
        if p["mode"] == "book" {
            let id = p["id"].as_str().ok_or("Missing recording")?.to_owned();
            let q = Selection {
                dataset: Some(id.clone()),
                from: p["from"].as_i64(),
                to: p["to"].as_i64(),
            };
            let Ok((d, r)) = state.select(&q) else {
                return Ok(
                    json!({"error":"No verified events in the requested range."})
                        .to_string()
                        .into_bytes(),
                );
            };
            let path = state
                .datasets
                .iter()
                .find(|e| e.info.digest == d.info.digest)
                .map(|e| e.path.clone())
                .unwrap_or_else(|| Path::new("data/sessions").join(&d.info.digest));
            p["path"] = json!(path);
            p["window"] = json!([r.start, r.end]);
        }
        worker("scripts/lab.py", &[], p)
    })
    .await
}
