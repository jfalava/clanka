/**
 * Fails when the committed dist/ is not what src/ builds. crates/cli/build.rs compiles every file
 * in dist/ into the clanka binary, so a change to src/ without `bun run build` would ship the old
 * page. It builds into a temporary directory and compares byte for byte, so dist/ is never touched.
 */
import { spawnSync } from "node:child_process";
import { mkdtempSync, readdirSync, readFileSync, rmSync } from "node:fs";
import { tmpdir } from "node:os";
import { join, relative } from "node:path";

const web = join(import.meta.dirname, "..");
const committed = join(web, "dist");

const files = (directory: string): Array<string> =>
  readdirSync(directory, { recursive: true, withFileTypes: true })
    .filter((entry) => entry.isFile())
    .map((entry) => relative(directory, join(entry.parentPath, entry.name)))
    .toSorted();

const built = mkdtempSync(join(tmpdir(), "clanka-web-dist-"));
try {
  const vite = spawnSync(
    "vite",
    ["build", "--outDir", built, "--emptyOutDir", "--logLevel", "warn"],
    {
      cwd: web,
      stdio: "inherit",
    },
  );
  if (vite.status !== 0) {
    process.exit(vite.status ?? 1);
  }
  const want = files(built);
  const have = files(committed);
  const stale = [
    ...want.filter((file) => !have.includes(file)).map((file) => `missing  dist/${file}`),
    ...have.filter((file) => !want.includes(file)).map((file) => `extra    dist/${file}`),
    ...want
      .filter((file) => have.includes(file))
      .filter(
        (file) => !readFileSync(join(built, file)).equals(readFileSync(join(committed, file))),
      )
      .map((file) => `changed  dist/${file}`),
  ];
  if (stale.length > 0) {
    console.error(
      `web/dist is not what web/src builds; run \`bun run --cwd web build\` and commit it:`,
    );
    console.error(stale.join("\n"));
    process.exitCode = 1;
  }
} finally {
  rmSync(built, { recursive: true, force: true });
}
