// Standalone numerical oracle. Inputs are candle open/close in units of 1/scale USD.
use std::io::{self, Read};
fn main() {
    let mut input = String::new();
    io::stdin().read_to_string(&mut input).unwrap();
    let mut it = input.split_whitespace().map(|s| s.parse::<i128>().unwrap());
    let mut next = || it.next().unwrap();
    let mut cash = next() * 100_000_000;
    let (allocation, fast, slow, fee, slip, mode) = (
        next(),
        next() as usize,
        next() as usize,
        next(),
        next(),
        next(),
    );
    let scale = next();
    let divisor = 10000 * scale;
    let mut closes: Vec<i128> = Vec::new();
    let (mut peak, mut position, mut total, mut count) = (cash, 0, 0, 0);
    while let Some(open) = it.next() {
        let close = it.next().unwrap();
        let n = closes.len();
        let sum = |k| closes[n - k..].iter().sum::<i128>();
        let long = if mode == 0 {
            n > 0
        } else if n < slow {
            false
        } else {
            (sum(fast) * slow as i128 - sum(slow) * fast as i128) * mode > 0
        };
        if long != (position > 0) {
            let px = open * (10000 + if long { slip } else { -slip });
            let notional = |q: i128| (px * q + divisor / 2) / divisor;
            let charge = |q| (notional(q) * fee + 5000) / 10000;
            let budget = cash * allocation / 100;
            let mut size = position;
            if long {
                size = budget * divisor * 10000 / px / (10000 + fee);
                while notional(size) + charge(size) > budget {
                    size -= 1;
                }
                while notional(size + 1) + charge(size + 1) <= budget {
                    size += 1;
                }
            }
            if size > 0 {
                cash += if long {
                    -notional(size)
                } else {
                    notional(size)
                };
                cash -= charge(size);
                total += charge(size);
                count += 1;
                position = if long { size } else { 0 };
            }
        }
        closes.push(close);
        let equity = cash + (position * close + scale / 2) / scale;
        peak = peak.max(equity);
        let loss = (peak - equity) * 100000000 / peak;
        println!("{equity} {loss} {total} {count}");
    }
}
