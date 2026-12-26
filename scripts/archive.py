"""Offline maintenance. Stop writers before backup, restore or pruning."""

import argparse, json, shutil, os
from datetime import date, timedelta, timezone, datetime
from history import ROOT, digest


def maintain(action, days, apply):
    if action == "prune":
        if days < 1:
            raise ValueError("Specify positive --days to keep")
        cutoff = str(datetime.now(timezone.utc).date() - timedelta(days=days))
        for folder in ROOT.glob("exchange=*/symbol=*/type=*/frame=*/date=*"):
            day = folder.name.split("=")[-1]
            if str(date.fromisoformat(day)) < cutoff:
                print(folder)
                if apply:
                    shutil.rmtree(folder)
        return
    import boto3

    bucket = boto3.resource("s3", endpoint_url=os.environ.get("QF_ENDPOINT")).Bucket(
        os.environ["QF_BUCKET"]
    )
    prefix = "quantforge/v1/"
    if action == "push":
        for m in ROOT.glob("exchange=*/symbol=*/type=*/frame=*/date=*/info.json"):
            p = m.with_name("part.parquet")
            sha = json.loads(m.read_text())["sha256"]
            if digest(p) != sha:
                raise ValueError(m)
            bucket.upload_file(str(p), prefix + sha)
            bucket.upload_file(str(m), prefix + m.relative_to(ROOT).as_posix())
    else:
        for obj in bucket.objects.filter(Prefix=prefix + "exchange="):
            name = obj.key[len(prefix) :]
            if not name.endswith("/info.json"):
                continue
            m = ROOT / name
            if not m.resolve().is_relative_to(ROOT.resolve()) or m.exists():
                continue
            m.parent.mkdir(parents=True, exist_ok=True)
            tmp = m.with_suffix(".partial")
            bucket.download_file(obj.key, str(tmp))
            sha = json.loads(tmp.read_text())["sha256"]
            part = m.with_name("part.partial")
            bucket.download_file(prefix + sha, str(part))
            if digest(part) != sha:
                raise ValueError(name)
            part.replace(m.with_name("part.parquet"))
            tmp.replace(m)


if __name__ == "__main__":
    p = argparse.ArgumentParser()
    p.add_argument("action", choices=["push", "restore", "prune"])
    p.add_argument("--days", type=int, default=0)
    p.add_argument("--apply", action="store_true")
    maintain(**vars(p.parse_args()))
