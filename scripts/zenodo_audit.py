"""Inspect the CC BY 4.0 record without extracting files or executing archive content."""
import hashlib
import json
import pathlib
import urllib.request
import zipfile
from collections import Counter

url = "https://zenodo.org/api/records/10600374"
with urllib.request.urlopen(url, timeout=45) as response:
    record = json.load(response)
assert record["metadata"]["license"]["id"].lower() == "cc-by-4.0"
print(record["metadata"]["title"], record["metadata"].get("description", "")[:1300])
print([(item["key"],item["size"],item["checksum"]) for item in record["files"]][:10])
item, = [x for x in record["files"] if x["key"] == "order-book-data.zip"]
path = pathlib.Path(item["key"])
if not path.exists():
    with urllib.request.urlopen(url + "/files/order-book-data.zip/content", timeout=180) as stream, path.open("xb") as out:
        while block := stream.read(1<<20):
            out.write(block)
            if out.tell() > item["size"]:
                raise ValueError("Unexpected download size")
with path.open("rb") as source:
    assert path.stat().st_size == item["size"]
    assert "md5:"+hashlib.file_digest(source,"md5").hexdigest() == item["checksum"]
with zipfile.ZipFile(path) as archive:
    names = archive.namelist()
    assert len(names)==len(set(names))
    print(len(names),names[:5],names[-3:], Counter(n.split("/")[0] for n in names).most_common(8))
    print("uncompressed",sum(i.file_size for i in archive.infolist()))
    for name in [n for n in names if not n.endswith("/")][:2]:
        with archive.open(name) as member:
            print(name,repr(member.read(650)))
    assert archive.testzip() is None
    print("ZIP integrity verified")

import datetime as dt
import gzip
import re
from decimal import Decimal, ROUND_HALF_UP

dest = pathlib.Path("public-demo/zenodo")
dest.mkdir(exist_ok=True)
year = dt.datetime(2022,1,1)
def side(levels, sign):
    out = []
    for x in levels:
        p = int((Decimal(x["price"])*100).to_integral_value(rounding=ROUND_HALF_UP))
        q = int(Decimal(x["volume"])*10**8)
        if p<=0 or q<=0 or (out and sign*(p-out[-1][0])<0):
            raise ValueError("invalid depth")
        if out and out[-1][0]==p:
            out[-1][1]+=q
        else:
            out.append([p,q])
    if not out or any(q>2**53-1 or p>2**53-1 for p,q in out):
        raise ValueError("empty or unsafe")
    return out[:10]

manifest = {}
with zipfile.ZipFile(path) as archive:
    print(sorted(set(n.rsplit("-",2)[0] for n in names)))
    for venue in sorted(set(n.split("-")[0] for n in names if "-BTC-USDT-" in n)):
        assert re.fullmatch("[A-Za-z0-9]+",venue)
        if venue.lower().startswith("coinbase"): continue
        rows, seen, errors = {},set(),Counter()
        for name in sorted(names):
            if not name.startswith(venue+"-BTC-USDT-"): continue
            with archive.open(name) as f:
                for line in f:
                    x=json.loads(line,parse_float=Decimal)
                    if not seen: print(venue,list(x),x["timestamp"])
                    d=dt.datetime.strptime(x["timestamp"],"%Y-%m-%d %H:%M:%S")
                    assert d.year==2022 and not (d.minute or d.second)
                    h=(d-year)//dt.timedelta(hours=1)
                    if h in seen:
                        rows.pop(h,None)
                        errors["duplicate"]+=1
                        continue
                    seen.add(h)
                    try:
                        a,b=side(x["ask"],1),side(x["bid"],-1)
                        if b[0][0]>=a[0][0]: raise ValueError("crossed")
                        rows[h]=[h,b,a]
                    except ValueError as e:
                        errors[str(e)]+=1
        print(venue,len(seen),len(rows),errors)
        if not rows: continue
        data=gzip.compress(json.dumps([rows[h] for h in sorted(rows)],separators=(",",":")).encode(),mtime=0)
        (dest/(venue+".gz")).write_bytes(data)
        manifest[venue]=[len(rows),hashlib.sha256(data).hexdigest()]
assert len(manifest)>=2
(dest/"index.json").write_text(json.dumps(manifest,indent=2)+"\n")
