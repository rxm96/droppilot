// Pure rules for the two update feeds of a release. Both point at the same
// Windows installer:
// - `latest.yml` is read by the Electron app (electron-updater), which so
//   updates itself to the Tauri app;
// - `latest.json` is read by the Tauri app (src-tauri/src/app/updates.rs).
import { createHash } from "node:crypto";

const REPO = "https://github.com/rxm96/droppilot";

/** Same name as the Electron installers, so links to it keep working. */
export const installerName = (version) => `DropPilot-Setup-${version}.exe`;

/** The installer and its signature among the files Tauri's bundler wrote. */
export function pickBundle(files, version) {
  const wanted = files.filter((f) => f.endsWith(`_${version}_x64-setup.exe`));
  if (wanted.length !== 1) {
    throw new Error(`Expected one installer for ${version}, found ${wanted.length}.`);
  }
  const signature = `${wanted[0]}.sig`;
  if (!files.includes(signature)) {
    throw new Error("The installer is not signed. Is TAURI_SIGNING_PRIVATE_KEY set?");
  }
  return { installer: wanted[0], signature };
}

export function electronFeed({ version, installer, date }) {
  const name = installerName(version);
  const sha512 = createHash("sha512").update(installer).digest("base64");
  return [
    `version: ${version}`,
    "files:",
    `  - url: ${name}`,
    `    sha512: ${sha512}`,
    `    size: ${installer.length}`,
    `path: ${name}`,
    `sha512: ${sha512}`,
    `releaseDate: '${date.toISOString()}'`,
    "",
  ].join("\n");
}

export function tauriFeed({ version, signature, date }) {
  const feed = {
    version,
    pub_date: date.toISOString(),
    platforms: {
      "windows-x86_64": {
        signature: signature.trim(),
        url: `${REPO}/releases/download/v${version}/${installerName(version)}`,
      },
    },
  };
  return `${JSON.stringify(feed, null, 2)}\n`;
}
