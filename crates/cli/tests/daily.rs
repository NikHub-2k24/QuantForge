use std::process::Command;

#[test]
fn validates_calendar_and_prices_before_estimation() {
    let path = std::env::temp_dir().join(format!("qf-daily-{}.json", std::process::id()));
    for (date, value, valid) in [
        ("2024-02-29", "101", true),
        ("2024-02-28", "101", false),
        ("2024-03-01", "101", false),
        ("2024-02-27", "101", false),
        ("2024-02-29", "0", false),
        ("2024-02-29", "-1", false),
    ] {
        std::fs::write(
            &path,
            serde_json::json!([["2024-02-28", "100"], [date, value]]).to_string(),
        )
        .unwrap();
        let out = Command::new(env!("CARGO_BIN_EXE_quantforge"))
            .args(["daily-risk", "--input"])
            .arg(&path)
            .output()
            .unwrap();
        assert_eq!(out.status.success(), valid, "{date} {value}");
        if valid {
            let report: serde_json::Value = serde_json::from_slice(&out.stdout).unwrap();
            assert_eq!(report["complete_days"], 1);
            assert!(report["sharpe"].is_null());
        }
    }
    std::fs::remove_file(path).unwrap();
}
