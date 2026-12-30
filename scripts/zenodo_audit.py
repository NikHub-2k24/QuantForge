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
