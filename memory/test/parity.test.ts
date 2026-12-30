// The assistant in the clanka command (cli/assistant.blood, over core/assistant.blood) and this one are one thing in two
// places: the same tools, worded the same, and the same answers. cli/assistant_tests.blood makes
// the calls of cli/assistant_cases.json too.
import { readFileSync } from "node:fs";
import { join } from "node:path";

import { Schema } from "effect";
import { expect, test } from "vitest";

import { hear } from "../src/mcp";
import { Rules } from "../src/rules";
import { Store } from "../src/store";
import { byWords, database } from "./database";

const read = (file: string) => readFileSync(join(import.meta.dirname, "../../cli", file), "utf8");
const core = (file: string) => readFileSync(join(import.meta.dirname, "../../core", file), "utf8");
const module = await WebAssembly.compile(
  readFileSync(join(import.meta.dirname, "../src/assistant.wasm")),
);
const Tools = Schema.fromJsonString(Schema.Array(Schema.Record(Schema.String, Schema.Unknown)));
const Words = Schema.fromJsonString(Schema.String);
const Cases = Schema.fromJsonString(
  Schema.Array(
    Schema.Struct({
      tool: Schema.String,
      arguments: Schema.Record(Schema.String, Schema.Unknown),
      says: Schema.Array(Schema.String),
      refused: Schema.Boolean,
    }),
  ),
);

function assistant() {
  const store = new Store(database(), {
    embedding: { model: "words" },
    now: () => Date.UTC(2026, 11, 26),
  });
  const rules = new Rules(module, {
    store,
    timeZone: "Europe/Madrid",
    now: () => Date.UTC(2026, 11, 26),
  });
  const embed = byWords();
  return async (method: string, params: object = {}) =>
    hear(
      rules,
      embed,
      { app: "a", assistant: "home" },
      JSON.stringify({ jsonrpc: "2.0", id: 1, method, params }),
    );
}

test("it offers the tools of the local one, with the same words", async () => {
  const local = core("assistant.blood");
  const tools = /const TOOLS: str = r##"(.*?)"##/su.exec(local)?.[1] ?? "";
  const instructions = /const INSTRUCTIONS: str = (".*")$/mu.exec(local)?.[1] ?? "";
  const ask = assistant();
  expect(await ask("tools/list")).toMatchObject({
    result: { tools: Schema.decodeSync(Tools)(tools) },
  });
  expect(await ask("initialize")).toMatchObject({
    result: { instructions: Schema.decodeSync(Words)(instructions) },
  });
});

test("it answers the calls that the local one answers, and alike", async () => {
  const file = read("assistant_cases.json");
  const ask = assistant();
  for (const { tool, arguments: given, says, refused } of Schema.decodeSync(Cases)(file)) {
    const answer = await ask("tools/call", { name: tool, arguments: given });
    expect(answer).toMatchObject({ result: { isError: refused } });
    for (const part of says) {
      expect(JSON.stringify(answer)).toContain(JSON.stringify(part).slice(1, -1));
    }
  }
});
