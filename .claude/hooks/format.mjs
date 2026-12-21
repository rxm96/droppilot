// PostToolUse hook: runs Prettier on a file Claude just wrote or edited,
// if it is one of the files `npm run format:check` covers.
import { execFileSync } from "node:child_process";
import { relative } from "node:path";

let input = "";
for await (const chunk of process.stdin) input += chunk;

const file = JSON.parse(input).tool_input?.file_path;
if (!file) process.exit(0);

const root = process.env.CLAUDE_PROJECT_DIR ?? process.cwd();
const rel = relative(root, file).replaceAll("\\", "/");
const covered =
  /^src\/.*\.(ts|tsx|css)$/.test(rel) || /^scripts\/(changelog|tauri)\/.*\.mjs$/.test(rel);
if (!covered) process.exit(0);

try {
  execFileSync("npx", ["prettier", "--write", "--log-level", "warn", rel], {
    cwd: root,
    stdio: "inherit",
    shell: process.platform === "win32",
  });
} catch {
  // A file Prettier cannot parse yet should not block the edit; format:check catches it later.
}
