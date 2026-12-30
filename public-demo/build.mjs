import {
  readFileSync as read,
  writeFileSync as write,
  mkdirSync,
  copyFileSync,
} from "node:fs";
import "./test.mjs";
mkdirSync("dist", { recursive: true });
for (const file of ["index.html", "style.css", "_headers", "icon.svg"])
  copyFileSync(file, "dist/" + file);
const engine = read("engine.js", "utf8").replaceAll(
  "export function",
  "function",
);
write(
  "dist/demo.js",
  '"use strict";\nconst ticks=' +
    read("ticks.json", "utf8").trim() +
    ";\n" +
    engine +
    "\n" +
    read("ui.js", "utf8"),
);
import { build } from "esbuild";
import { statSync, readdirSync } from "node:fs";
copyFileSync("app.html", "dist/app.html");
copyFileSync(
  "node_modules/@astral-sh/ruff-wasm-web/ruff_wasm_bg.wasm",
  "dist/ruff.wasm",
);
const licensed = process.env.QF_LICENSED_FEEDS === "1";
if (licensed)
  write(
    "dist/_headers",
    read("_headers", "utf8").replace(
      "wss://ws.kraken.com;",
      "wss://ws.kraken.com wss://ws-feed.exchange.coinbase.com;",
    ),
  );
await build({
  entryPoints: ["src/execution/worker.ts"],
  bundle: true,
  minify: true,
  outfile: "dist/study.js",
  target: "es2022",
  define: { "process.env.NODE_ENV": '"production"' },
});
for (const file of readdirSync("zenodo").filter((x) => x.endsWith(".gz")))
  copyFileSync("zenodo/" + file, "dist/" + file + ".bin");
await build({
  entryPoints: ["src/execution/hourly.worker.ts"],
  bundle: true,
  minify: true,
  outfile: "dist/hourly.js",
  target: "es2022",
});
const result = await build({
  entryPoints: ["src/app.tsx"],
  bundle: true,
  jsx: "automatic",
  minify: true,
  metafile: true,
  loader: { ".woff2": "file" },
  outfile: "dist/app.js",
  target: "es2022",
  define: {
    LICENSED_FEEDS: JSON.stringify(licensed),
    "process.env.NODE_ENV": '"production"',
  },
});
const packages = new Set(
  Object.keys(result.metafile.inputs).flatMap(
    (path) => path.match(/^node_modules\/(?:@[^/]+\/)?[^/]+/)?.[0] ?? [],
  ),
);
let notices = read("../LICENSE", "utf8");
for (const path of packages) {
  const license = readdirSync(path).find((f) =>
    /^licen[cs]e(\.md|\.txt)?$/i.test(f),
  );
  if (!license && path.startsWith("node_modules/@uiw/")) {
    notices += "\n" + path + "\n" + read("notices/uiwjs", "utf8");
    continue;
  }
  if (!license && path.endsWith("fancy-canvas")) {
    notices += "\n" + path + "\n" + read("notices/fancy-canvas", "utf8");
    continue;
  }
  if (!license) throw Error("Missing license: " + path);
  notices +=
    "\n\n" + path.slice(13) + "\n" + read(path + "/" + license, "utf8");
}
write("dist/licenses.txt", notices);
for (const file of readdirSync("dist"))
  if (statSync("dist/" + file).size >= 25 * 1024 ** 2)
    throw Error("Oversized asset " + file);
