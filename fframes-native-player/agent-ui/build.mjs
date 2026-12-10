import { execFileSync } from "node:child_process";
import { resolve } from "node:path";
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
// Load the shared registry source with the sidebar's own React and Base UI dependencies.
const registry = {
  name: "rhea-components",
  setup(builder) {
    builder.onResolve(
      { filter: /^@\/components\/ui\/[a-z-]+$/ },
      ({ path }) => ({
        path: resolve(
          "../../ui-lab/src/components/ui",
          path.split("/").pop() + ".tsx"
        ),
        namespace: "rhea",
      })
    );
    builder.onLoad({ filter: /.*/, namespace: "rhea" }, ({ path }) => ({
      contents: readFileSync(path, "utf8"),
      loader: "tsx",
      resolveDir: process.cwd(),
    }));
  },
};
const fontRoot = "node_modules/@fontsource-variable/inter";
const fonts = readFileSync(fontRoot + "/index.css", "utf8").replace(
  /url\(\.\/(files\/[\w-]+\.woff2)\)/g,
  (_, file) =>
    "url(data:font/woff2;base64," +
    readFileSync(fontRoot + "/" + file).toString("base64") +
    ")"
);
const js = (
  await build({
    entryPoints: ["src/chat.jsx"],
    jsx: "automatic",
    plugins: [registry],
    bundle: true,
    write: false,
    minify: true,
    define: { "process.env.NODE_ENV": '"production"' },
    legalComments: "inline",
  })
).outputFiles[0].text.replaceAll("</script", "<\\/script");
writeFileSync(
  "bundle.html",
  '<!doctype html><html lang="en" class="dark"><meta charset="utf-8"><meta name="viewport" content="width=device-width,initial-scale=1"><meta http-equiv="Content-Security-Policy" content="default-src \'none\'; script-src \'unsafe-inline\'; style-src \'unsafe-inline\'; font-src data:; img-src data:"><title>Agent</title><style>' +
    fonts +
    css +
    readFileSync("src/chat.css", "utf8") +
    '</style><body><div id="root"></div><script>' +
    js +
    "</script></body></html>"
);

// Libraries has a separate entry so the Agent transcript is never loaded into its webview.
const libraryJs = (
  await build({
    entryPoints: ["src/libraries.jsx"],
    plugins: [registry],
    jsx: "automatic",
    bundle: true,
    write: false,
    minify: true,
    legalComments: "inline",
    define: { "process.env.NODE_ENV": '"production"' },
  })
).outputFiles[0].text.replaceAll("</script", "<\\/script");
writeFileSync(
  "libraries.html",
  `<!doctype html><html lang="en" class="dark"><meta charset="utf-8"><meta name="viewport" content="width=device-width,initial-scale=1"><meta http-equiv="Content-Security-Policy" content="default-src 'none'; script-src 'unsafe-inline'; style-src 'unsafe-inline'"><title>Libraries</title><style>${execFileSync(process.execPath, ["node_modules/@tailwindcss/cli/dist/index.mjs", "-i", "src/libraries-theme.css", "--minify"], { encoding: "utf8" })}${readFileSync("src/libraries.css", "utf8")}</style><div id="root"></div><script>${libraryJs}</script></html>`
);

const inspectorJs = (
  await build({
    entryPoints: ["src/inspector.jsx"],
    plugins: [registry],
    jsx: "automatic",
    bundle: true,
    write: false,
    minify: true,
    legalComments: "inline",
    define: { "process.env.NODE_ENV": '"production"' },
  })
).outputFiles[0].text.replaceAll("</script", "<\\/script");
writeFileSync(
  "inspector.html",
  `<!doctype html><html lang="en" class="dark"><meta charset="utf-8"><meta name="viewport" content="width=device-width,initial-scale=1"><meta http-equiv="Content-Security-Policy" content="default-src 'none'; script-src 'unsafe-inline'; style-src 'unsafe-inline'"><title>Inspector</title><style>${execFileSync(process.execPath, ["node_modules/@tailwindcss/cli/dist/index.mjs", "-i", "src/inspector-theme.css", "--minify"], { encoding: "utf8" })}${readFileSync("src/inspector.css", "utf8")}</style><div id="root"></div><script>${inspectorJs}</script></html>`
);
