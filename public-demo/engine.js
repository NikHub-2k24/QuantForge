// Price in tenths of USD, trade volume in micro-BTC. Never fill a gap.
export function bars(ticks, seconds) {
  const rows = [];
  for (const [ms, p, v] of ticks) {
    const t = Math.floor(ms / (seconds * 1000)) * seconds;
    if (rows.at(-1)?.t !== t) rows.push({ t, o: p, h: p, l: p, c: p, v: 0 });
    const x = rows.at(-1);
    x.h = Math.max(x.h, p);
    x.l = Math.min(x.l, p);
    x.c = p;
    x.v += v;
  }
  return rows;
}

export function means(rows, n) {
  let sum = 0;
  return rows.map(({ c }, i) => {
    sum += c - (rows[i - n]?.c ?? 0);
    return i + 1 < n ? null : sum / n;
  });
}

// Cash in 10^-8 USD. Notional and fee each round half up.
// Size in satoshis by binary search to keep every debit within budget.
export function simulate(
  rows,
  { capital, fast, slow, fee, slip, allocation },
  kind,
  scale = 10,
) {
  const factor = BigInt(scale),
    denom = factor * 10000n;
  const unit = 100000000n,
    initial = BigInt(capital) * unit;
  let cash = initial,
    qty = 0n,
    fees = 0n,
    peak = initial,
    dd = 0n;
  const fills = [],
    curve = [],
    drawdown = [],
    a = means(rows, fast),
    b = means(rows, slow);
  for (let i = 0; i < rows.length; i++) {
    const x = rows[i];
    if (i > 0) {
      const enter =
        kind === "hold" ||
        (b[i - 1] != null &&
          (kind === "trend" ? a[i - 1] > b[i - 1] : a[i - 1] < b[i - 1]));
      if (enter !== qty > 0n) {
        const rate = BigInt(x.o) * BigInt(10000 + (enter ? slip : -slip));
        const value = (q) => (q * rate + denom / 2n) / denom;
        const cost = (q) => (value(q) * BigInt(fee) + 5000n) / 10000n;
        let size = qty;
        if (enter) {
          const budget = (cash * BigInt(allocation)) / 100n;
          let lo = 0n,
            hi = ((budget + 1n) * denom) / rate + 1n;
          while (lo + 1n < hi) {
            const mid = (lo + hi) / 2n;
            if (value(mid) + cost(mid) <= budget) lo = mid;
            else hi = mid;
          }
          size = lo;
        }
        if (size) {
          const charge = cost(size);
          cash += (enter ? -value(size) : value(size)) - charge;
          qty = enter ? size : 0n;
          fees += charge;
          fills.push({
            i,
            buy: enter,
            size,
            price: Number(rate) / Number(denom),
            charge,
            cash,
          });
        }
      }
    }
    const equity = cash + (qty * BigInt(x.c) + factor / 2n) / factor;
    if (equity > peak) peak = equity;
    const loss = ((peak - equity) * unit) / peak;
    if (loss > dd) dd = loss;
    curve.push(equity);
    drawdown.push(loss);
  }
  return {
    kind,
    curve,
    drawdown,
    fees,
    dd,
    fills,
    initial,
    final: curve.at(-1) ?? initial,
  };
}
