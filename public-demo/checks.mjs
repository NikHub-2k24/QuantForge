import { build } from "esbuild";
import { unlinkSync } from "node:fs";
const outfile = ".execution-check.mjs";
await build({
  entryPoints: ["feed.test.ts"],
  bundle: true,
  platform: "node",
  format: "esm",
  packages: "external",
  outfile,
});
try {
  await import("./" + outfile);
} finally {
  unlinkSync(outfile);
}
