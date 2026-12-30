"""Exercise the built application in Chromium. Intercept static requests, no server."""
import json
import mimetypes
import shutil
import zlib
from pathlib import Path
from urllib.parse import urlparse
from playwright.sync_api import sync_playwright

root = Path("dist").resolve()
headers = dict(line.strip().split(": ",1) for line in (root/"_headers").read_text().splitlines()[1:])
errors = []

def static(route):
    url = urlparse(route.request.url)
    if url.hostname == "api.kraken.com":
        return route.abort()
    path = (root / url.path.lstrip("/")).resolve()
    if url.hostname != "demo.test" or path.parent != root or not path.is_file():
        errors.append(url.path)
        return route.abort()
    route.fulfill(path=path,headers=headers,content_type=mimetypes.guess_type(path)[0])

def snapshot(ws, bad=False):
    crc = zlib.crc32(b"101012100012")
    ws.send(json.dumps({"channel":"book","type":"snapshot","data":[{
        "symbol":"BTC/USD","asks":[{"price":"101.0","qty":"1.2"}],
        "bids":[{"price":"100.0","qty":"1.2"}],"checksum":0 if bad else crc}]}))

with sync_playwright() as w:
    browser=w.chromium.launch(executable_path=shutil.which("google-chrome") or shutil.which("chromium"))
    p=browser.new_page(viewport={"width":1440,"height":940})
    p.set_default_timeout(6000)
    p.on("pageerror",lambda e:errors.append(str(e)))
    p.on("dialog", lambda dialog: dialog.accept(dialog.default_value))
    p.route("**/*",static)
    sockets=[]
    def connect(ws):
        sockets.append(ws)
        ws.on_message(lambda raw: snapshot(ws) if json.loads(raw)["params"]["channel"]=="book" else None)
    p.route_web_socket("wss://ws.kraken.com/v2",connect)
    def go(name):
        p.locator("nav").get_by_role("button",name=name,exact=True).click()
    def click(name):
        p.get_by_role("button",name=name,exact=True).first.click()
    p.goto("https://demo.test/index.html")
    p.get_by_text("Launch Application",exact=False).first.click()
    p.get_by_text("Kraken history unavailable",exact=False).first.wait_for()
    assert not p.locator("canvas").count()
    p.get_by_label("Data source").select_option("fixture")
    click("Indicators")
    for name in ["SMA","EMA","Bands","MACD","VWAP","RSI","Volume"]:
        click(name)
    go("Historical Replay")
    click("Restart")
    click("Play")
    p.get_by_text("2 / 100 ·",exact=False).first.wait_for()
    click("Pause")
    go("Strategy Backtesting")
    for name,model in [("First","trend"),("Second","hold")]:
        p.locator("[name=model]").select_option(model)
        click("Run backtest")
        p.get_by_label("Experiment name").fill(name)
        click("Save experiment")
    go("Strategy Comparison")
    p.get_by_text("Second",exact=True).first.wait_for()
    for kind in ["CSV","JSON"]:
        with p.expect_download() as event:
            click(kind)
        assert event.value.path().stat().st_size>50
    go("Market Explorer")
    p.get_by_text("CRC verified",exact=False).first.wait_for()
    snapshot(sockets[-1],True)
    p.get_by_text("retrying",exact=False).first.wait_for()
    go("Paper Trading")
    click("Paper buy")
    snapshot(sockets[-1])
    p.get_by_text("Bought ",exact=False).first.wait_for()
    go("Settings")
    click("Off")
    go("Strategy Lab")
    p.locator(".cm-content").wait_for()
    assert p.locator('[aria-label="Open example"] option').count()==11
    p.get_by_label("Open example").select_option(index=2)
    p.locator('button[title="Ctrl+Shift+F"]:enabled').wait_for()
    p.locator('button[title="Ctrl+Shift+F"]').click()
    click("Save version")
    p.get_by_text("Saved locally",exact=False).first.wait_for()
    go("Data Management")
    p.get_by_label("Data source").select_option("kraken")
    sample={"error":[],"result":{"XXBTZUSD":[[1700000000+i*3600,"5","6","3","4","5","1",1] for i in range(4)]}}
    p.locator('input[type=file]').set_input_files({"name":"test.json","mimeType":"application/json","buffer":json.dumps(sample).encode()})
    p.get_by_text("Imported 3",exact=False).first.wait_for()
    p.reload()
    go("Paper Trading")
    p.get_by_text("Bought ",exact=False).first.wait_for()
    go("Strategy Lab")
    assert p.locator(".cm-content").inner_text()
    go("Execution Analytics")
    assert p.get_by_role("button",name="Connect venues").is_disabled()
    click("Historical BTC/USDT · Zenodo 2022")
    click("Next snapshot")
    assert not p.get_by_label("TWAP slices").count()
    click("Compare matched hours")
    p.get_by_text("4870 comparable",exact=False).wait_for()
    with p.expect_download() as study:
        click("Hourly JSON")
    import subprocess,sys
    subprocess.run([sys.executable,"verify_history.py",str(study.value.path())],check=True)
    p.get_by_label("Include locked").check()
    p.get_by_text("8441 comparable",exact=False).wait_for()
    p.locator(".execution select").first.select_option("Huobi")
    p.get_by_text("Huobi BTC",exact=True).wait_for()
    p.get_by_label("Order BTC",exact=True).fill("10000")
    p.get_by_text("incomplete",exact=False).first.wait_for()
    click("Back to BTC/USD sessions")
    click("Load synthetic test")
    click("Fee-aware")
    p.get_by_label("Order BTC",exact=True).fill("1")
    p.get_by_text("Partial",exact=False).first.wait_for()
    p.get_by_label("Order BTC",exact=True).fill("0.05")
    p.get_by_label("Side",exact=True).select_option(label="Sell")
    p.get_by_label("Latency ms").fill("50")
    p.get_by_label("TWAP slices").fill("2")
    click("Save execution")
    click("Run study")
    p.get_by_text("Study JSON",exact=True).wait_for()
    assert p.locator(".heat tbody tr").count()==31
    with p.expect_download() as exported:
        click("Export tape JSON")
    p.locator(".execution input[type=checkbox]").check()
    p.locator(".execution input[type=file]").set_input_files(exported.value.path())
    p.get_by_text("Delete tape",exact=True).wait_for()
    p.reload()
    go("Execution Analytics")
    click("Restore")
    assert p.get_by_label("TWAP slices").input_value()=="2"
    p.set_viewport_size({"width":390,"height":850})
    assert p.evaluate("document.documentElement.scrollWidth <= innerWidth")
    p.set_viewport_size({"width":1440,"height":940})
    go("Paper Trading")
    p.get_by_text("Bought ",exact=False).first.wait_for()
    go("Overview")
    p.set_viewport_size({"width":390,"height":850})
    assert p.evaluate("document.documentElement.scrollWidth <= innerWidth")
    assert not errors, errors
    browser.close()
    print("All ten static workspaces passed")
