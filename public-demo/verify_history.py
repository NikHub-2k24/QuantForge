"""Independent Decimal cross-check of exported hourly research JSON."""
import gzip
import json
import sys
from decimal import Decimal as D
from pathlib import Path

root = Path(__file__).resolve().parent / "zenodo"
manifest = json.loads((root/"index.json").read_text())
report = json.loads(Path(sys.argv[1]).read_text())
names = report["venues"]
assert len(set(names)) == 2 and set(names) <= manifest.keys()
cfg = report["settings"]
direction = 1 if cfg["buy"] else -1
quantity = D(cfg["qty"])
books = [{h:(b,a) for h,b,a in json.loads(gzip.decompress((root/(v+".gz")).read_bytes()))} for v in names]
hours = sorted(books[0].keys() & books[1].keys())
assert hours == [r["hour"] for r in report["rows"]]

def cost(levels):
    left, paid = quantity, D(0)
    for price,size in sorted(levels, reverse=direction<0):
        take = min(left,size)
        paid += take * price
        left -= take
        if not left:
            return paid

sample = []
for row in report["rows"]:
    pair = [book[row["hour"]] for book in books]
    mid = D(max(b[0][0] for b,a in pair)+min(a[0][0] for b,a in pair))/200
    ladders = [[(D(p)/100*(1+direction*D(cfg["fees"][i])/10000),
                 D(q*(100-cfg["cuts"][i])//100)/10**8)
                for p,q in book[int(cfg["buy"])]] for i,book in enumerate(pair)]
    singles = [value for levels in ladders if (value:=cost(levels)) is not None]
    routed = cost(ladders[0]+ladders[1])
    if not singles:
        assert row["saving"] is None
        continue
    best = (min if direction==1 else max)(singles)
    saving = direction*(best-routed)
    bp = saving*10000/(quantity*mid)
    for key, value in [("saving",saving), ("bp",bp), ("single",best), ("routed",routed)]:
        assert abs(D(str(row[key]))-value) < D("0.000000001"), (row,key,value)
    crossed = max(b[0][0] for b,a in pair) >= min(a[0][0] for b,a in pair)
    assert crossed == row["crossed"]
    if report["includeCrossed"] or not crossed:
        sample.append(bp)
sample.sort()
print(names, cfg, len(hours), len(sample))
if sample:
    print("positive",sum(v>0 for v in sample),"mean bp",sum(sample)/len(sample),
          "median and p95 bp",*[sample[(len(sample)*p-1)//100] for p in (50,95)])
