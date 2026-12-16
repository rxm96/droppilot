// After `npm run tauri:build`: puts the installer and both update feeds into
// `release/`, where the build workflow picks up its artifacts.
import { copyFileSync, mkdirSync, readdirSync, readFileSync, writeFileSync } from "node:fs";
import { join } from "node:path";
import { fileURLToPath } from "node:url";
import { electronFeed, installerName, pickBundle, tauriFeed } from "./feeds.mjs";

const root = fileURLToPath(new URL("../..", import.meta.url));
const bundleDir = join(root, "src-tauri/target/release/bundle/nsis");
const outDir = join(root, "release");

const { version } = JSON.parse(readFileSync(join(root, "package.json"), "utf8"));
const bundle = pickBundle(readdirSync(bundleDir), version);
const installer = readFileSync(join(bundleDir, bundle.installer));
const signature = readFileSync(join(bundleDir, bundle.signature), "utf8");
const date = new Date();

mkdirSync(outDir, { recursive: true });
copyFileSync(join(bundleDir, bundle.installer), join(outDir, installerName(version)));
writeFileSync(join(outDir, "latest.yml"), electronFeed({ version, installer, date }));
writeFileSync(join(outDir, "latest.json"), tauriFeed({ version, signature, date }));
console.log(`release/: ${installerName(version)}, latest.yml, latest.json`);
