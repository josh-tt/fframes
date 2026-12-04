import { execFileSync } from "node:child_process";
import { build } from "esbuild";
import { readFileSync, writeFileSync } from "node:fs";
const css = execFileSync(
  process.execPath,
  [
    "node_modules/@tailwindcss/cli/dist/index.mjs",
    "-i",
    "src/theme.css",
    "--minify",
  ],
  { encoding: "utf8" }
);
const js = (
  await build({
    entryPoints: ["src/chat.jsx"],
    jsx: "automatic",
    bundle: true,
    write: false,
    minify: true,
    define: { "process.env.NODE_ENV": '"production"' },
    legalComments: "inline",
  })
).outputFiles[0].text.replaceAll("</script", "<\\/script");
writeFileSync(
  "bundle.html",
  '<!doctype html><html lang="en"><meta charset="utf-8"><meta name="viewport" content="width=device-width,initial-scale=1"><meta http-equiv="Content-Security-Policy" content="default-src \'none\'; script-src \'unsafe-inline\'; style-src \'unsafe-inline\'; img-src data:"><title>Agent</title><style>' +
    css +
    readFileSync("src/chat.css", "utf8") +
    '</style><body><div id="root"></div><script>' +
    js +
    "</script></body></html>"
);
