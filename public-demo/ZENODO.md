# Historical execution study

Robert Henker, Daniel Atzberger, Jan Ole Vollmer, Willy Scheibel and Jürgen
Döllner (2024), [Order Book Data from Six Crypto-Exchanges](https://doi.org/10.5281/zenodo.10600374),
[CC BY 4.0](https://creativecommons.org/licenses/by/4.0/).
The included adapted datasets retain that licence. Related research
[Athena](https://doi.org/10.1002/nem.2266). The scenarios below are QuantForge
calculations and do not replicate the paper's experiments.

## Data and coverage

Run `python scripts/zenodo_audit.py` from the repository root with Python 3.11+
and Zenodo access. It reads or downloads order-book-data.zip (54,475,915 bytes,
MD5 f1c7535f1287e4baccd2e8d2761610b1), checks record licence, size, digest,
member names and CRCs, and rewrites the six compact assets and SHA-256 manifest.
Keep the raw ZIP out of Git. Gzip bytes may differ across zlib versions.
The app fetches only the chosen pair of venues, verifies both digests and
decompresses in the browser. No IndexedDB schema changes.

Only BTC/USDT is used. ETH and XRP are outside the BTC engine. Each venue had
8,760 unique 2022 hourly labels. Source timestamps carry no offset. Join on
identical labels without inferring UTC, interpolating, or carrying books forward.
For each side convert decimal source prices to nearest 0.01 USDT (half up),
floor individual quantities to satoshis, combine adjacent equal normalized
prices and keep at most ten price levels. Rounding can affect small savings.
Reject duplicate hours, empty sides, nonpositive or disordered normalized
levels, unsafe integers and internally locked or crossed books. Retained hours
were Bequant 8,493, Binance 8,450, Bitstamp 8,724, CEXIO 8,704, Huobi 8,690
and Kraken 8,750.

## Simulation

Each observation resets liquidity and assumes pre-funded venues, one-satoshi
minimum, no notional floor, instantaneous fills, no settlement or transfer
cost, no market response beyond consuming displayed levels. Scenario fees and
minimums do not represent verified historical exchange rules. Haircuts floor
remaining size per level. The existing fixed-point engine compares individual
sweeps, best complete single venue, equal split and fee-aware routing.
VWAP = gross / filled BTC. Signed slippage = direction × (gross − filled ×
consolidated midpoint), where direction is +1 for buys and −1 for sells.
All-in value = gross + direction × fees. The OTC threshold divides that value
by complete quantity and is hypothetical. Savings = direction × (best single
all-in − routed all-in). Divide by requested BTC × midpoint and multiply by
10,000 for bp. Cost bp uses signed slippage plus fees over the same denominator.
Partial results never count toward savings. Cost includes all complete routes.

Matching labels cannot establish simultaneity. Exclude locked or crossed
composites by default, with a sensitivity toggle. Exports retain all matched
hours. JSON hour zero means Jan 1 at 00:00 source time. The filter uses
includeCrossed and each row's crossed flag. No latency, TWAP, markouts,
historical queue position or realized profitability can be inferred.

## Reproduction

Choose Binance then Kraken. Use 0.1 BTC and run the full year. Of 8,441 matched
hours, 3,571 were locked or crossed. All 4,870 remaining observations completed
both benchmarks in these scenarios. Percentiles are nearest rank with equal
weight per hour. These observations can be serially correlated.

| Side | Fees bp A/B | Haircut % A/B | Positive hours | Mean bp | Median bp | p95 bp |
|---|---|---|---:|---:|---:|---:|
| Buy | 10/10 | 0/0 | 283 | 0.01166 | 0 | 0.00203 |
| Buy | 11/10 | 0/0 | 487 | 0.01017 | 0 | 0.03325 |
| Sell | 11/10 | 0/50 | 787 | 0.02073 | 0 | 0.12712 |

From public-demo run `python verify_history.py /path/to/hourly.json`.
The independent Decimal implementation sweeps each venue and a globally
sorted fee-adjusted ladder from the same normalized books. It checks matched
hours, complete benchmark values and savings against the browser export.
