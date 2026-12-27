from playwright.sync_api import sync_playwright
import shutil
from pathlib import Path

with sync_playwright() as pw:
    b = pw.chromium.launch(executable_path=shutil.which("google-chrome") or shutil.which("chromium"))
    p = b.new_page()
    errors = []
    p.on("pageerror", lambda e: errors.append(str(e)))
    p.on("request", lambda r: errors.append(r.url) if not r.url.startswith("https://demo.test/") else None)
    for file in ["index.html","demo.js","style.css","icon.svg"]:
        p.route("https://demo.test/"+file,lambda route: route.fulfill(path=Path("dist")/route.request.url.split("/")[-1]))
    p.goto("https://demo.test/index.html")
    p.set_default_timeout(4000)
    assert p.inner_text("#count") == "100/100"
    assert p.locator("#results tr").count() == 3
    assert p.locator("#ledger tr").count() == 6
    p.click("#ema")
    p.click("#reset")
    assert p.inner_text("#count") == "1/100"
    p.click("#play")
    p.wait_for_function("document.querySelector('#count').textContent !== '1/100'")
    p.click("#play")
    p.select_option("#period", "2")
    p.select_option("#strategy", "hold")
    p.fill("#capital","15000")
    p.click("#settings button")
    assert "Buy & hold" in p.inner_text("#active")
    assert "Applied" in p.inner_text("#notice")
    p.select_option("#metric","drawdown")
    p.fill("#fast","22")
    p.click("#settings button")
    assert "shorter" in p.inner_text("#notice")
    for w in [390,768,1440]:
        p.set_viewport_size({"width":w,"height":900})
        assert p.evaluate("document.documentElement.scrollWidth <= innerWidth"), w
    assert not errors, errors
    b.close()
