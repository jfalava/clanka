// The committed WebAssembly module must be built from the core and bridge
// sources in the tree. `memory/wasm/build.sh` writes the hash it was built at.
import { createHash } from "node:crypto";
import { readdirSync, readFileSync } from "node:fs";
import { join, relative } from "node:path";

import { expect, test } from "vitest";

const root = join(import.meta.dirname, "../..");

function sources(dir: string): string[] {
  const out: string[] = [];
  const walk = (at: string) => {
    for (const entry of readdirSync(at, { withFileTypes: true })) {
      const full = join(at, entry.name);
      if (entry.isDirectory()) {
        walk(full);
      } else if (
        entry.isFile() &&
        entry.name.endsWith(".blood") &&
        !entry.name.endsWith("_tests.blood")
      ) {
        out.push(relative(root, full).split("\\").join("/"));
      }
    }
  };
  walk(join(root, dir));
  return out;
}

function sourcesHash(): string {
  const hash = createHash("sha256");
  const listed = [...sources("core"), ...sources("memory/wasm")].sort((a, b) =>
    a < b ? -1 : a > b ? 1 : 0,
  );
  for (const file of ["workspace.blood", ...listed]) {
    hash.update(file);
    hash.update("\0");
    hash.update(readFileSync(join(root, file)));
  }
  return hash.digest("hex");
}

test("the committed module matches the sources it was built from", async () => {
  const recorded = readFileSync(join(root, "memory/src/assistant.wasm.hash"), "utf8")
    .trim()
    .split("\n");
  expect(recorded).toContain(`sources ${sourcesHash()}`);
  const module = readFileSync(join(root, "memory/src/assistant.wasm"));
  expect(recorded).toContain(`binary ${createHash("sha256").update(module).digest("hex")}`);
  expect(WebAssembly.validate(module)).toBe(true);
  const compiled = await WebAssembly.compile(module);
  const exported = WebAssembly.Module.exports(compiled).map((one) => one.name);
  expect(exported).toEqual(
    expect.arrayContaining(["clanka_call", "blood_alloc", "blood_free", "memory"]),
  );
  expect(WebAssembly.Module.imports(compiled)).toEqual(
    expect.arrayContaining([
      expect.objectContaining({ module: "env", name: "clanka_host" }),
      expect.objectContaining({ module: "env", name: "clanka_vectors" }),
    ]),
  );
});
