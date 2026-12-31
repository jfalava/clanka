// Measures how well a Workers AI model brings up what was kept, with the rules
// in core/assistant.blood compiled to WebAssembly: `bun bench/recall.ts`. It
// calls the models through the `cf` CLI, signed in, and costs a fraction of a
// cent. Run it before changing EMBEDDING in src/embed.ts or a threshold in
// core/assistant.blood (and rebuild the module with memory/wasm/build.sh).
//
// Questions alternate between a half to pick a threshold on and a half that
// shows whether it holds for others.
import { execFileSync } from "node:child_process";
import { readFileSync } from "node:fs";
import { join } from "node:path";

import { Schema } from "effect";

import { EMBEDDING } from "../src/embed";
import { Rules } from "../src/rules";
import { Store } from "../src/store";
import { database } from "../test/database";

const root = join(import.meta.dirname, "../..");
const module = await WebAssembly.compile(readFileSync(join(root, "memory/src/assistant.wasm")));
const core = readFileSync(join(root, "core/assistant.blood"), "utf8");
const setting = (name: string) =>
  new RegExp(`const ${name}: f64 = ([0-9.]+)`, "u").exec(core)?.[1] ?? "?";
const MIN_RELEVANCE = setting("MIN_RELEVANCE");
const DUPLICATE_SIMILARITY = setting("DUPLICATE_SIMILARITY");

const Pairs = Schema.Array(Schema.Tuple([Schema.String, Schema.String]));
const cases = Schema.decodeUnknownSync(
  Schema.Struct({
    memories: Schema.Array(Schema.String),
    questions: Schema.Array(Schema.Tuple([Schema.String, Schema.Int])),
    unrelated: Schema.Array(Schema.String),
    copies: Pairs,
    different: Pairs,
  }),
)(JSON.parse(readFileSync(`${import.meta.dirname}/recall.json`, "utf8")));

/** The one in use, and what it was chosen over. */
const MODELS = [EMBEDDING.model, "@cf/google/embeddinggemma-2", "@cf/qwen/qwen3-embedding-0.6b"];

/** What EmbeddingGemma wants before a text, by what the text is for. */
const PREFIX = { question: "task: search result | query: ", memory: "title: none | text: " };

const Vectors = Schema.Array(Schema.Array(Schema.Finite));
const Answer = Schema.Union([
  Schema.Struct({ data: Schema.Array(Schema.Struct({ embedding: Schema.Array(Schema.Finite) })) }),
  Schema.Struct({ data: Vectors }),
]);
const ToolResult = Schema.Struct({
  content: Schema.Array(Schema.Struct({ text: Schema.String })),
  isError: Schema.Boolean,
});

function embed(model: string, texts: readonly string[], as: keyof typeof PREFIX): Float32Array[] {
  const gemma = model.includes("embeddinggemma");
  const input = texts.map((text) => (gemma ? PREFIX[as] + text : text));
  const body = JSON.stringify(model.endsWith("embeddinggemma-2") ? { input } : { text: input });
  const out: unknown = JSON.parse(
    execFileSync("cf", ["ai", "run", model, "--quiet", "--body", body], {
      encoding: "utf8",
      maxBuffer: 1 << 28,
    }),
  );
  return Schema.decodeUnknownSync(Answer)(out).data.map(
    (one) => new Float32Array("embedding" in one ? one.embedding : one),
  );
}

function assistant(model: string) {
  const store = new Store(database(), { embedding: { model }, now: () => 0 });
  const rules = new Rules(module, { store, timeZone: "UTC", now: () => 0 });
  return { store, rules };
}

function textOf(rules: Rules, name: string, arguments_: object, vector: Float32Array): string {
  const reply = rules.tools({ name, arguments: arguments_ }, "bench", "bench", vector);
  if (reply.kind !== "result") {
    throw new Error(`${name} answered ${reply.kind}`);
  }
  const result = Schema.decodeUnknownSync(ToolResult)(JSON.parse(reply.json));
  const said = result.content[0]?.text ?? "";
  if (result.isError) {
    throw new Error(`${name} failed: ${said}`);
  }
  return said;
}

const vectorAt = (vectors: readonly Float32Array[], at: number, what: string): Float32Array => {
  const vector = vectors[at];
  if (vector === undefined || vector.length === 0) {
    throw new Error(`${what} came back without a vector`);
  }
  return vector;
};

for (const model of MODELS) {
  const memories = embed(model, cases.memories, "memory");
  const questions = embed(
    model,
    cases.questions.map(([question]) => question),
    "question",
  );
  const unrelated = embed(model, cases.unrelated, "question");
  const { store, rules } = assistant(model);
  if (memories.length !== cases.memories.length) {
    throw new Error(
      `${model} answered ${memories.length} vectors for ${cases.memories.length} memories`,
    );
  }
  cases.memories.forEach((text, i) => {
    store.keep("bench", text, "fact", text, [], null, null, vectorAt(memories, i, model));
  });
  const shown = (question: string, vector: Float32Array) =>
    [...textOf(rules, "recall", { query: question }, vector).matchAll(/^- #(\d+)/gmu)].map(
      (one) => Number(one[1]) - 1,
    );
  const answers = cases.questions.map(([question], i) =>
    shown(question, vectorAt(questions, i, model)),
  );
  const right = (half: number) =>
    cases.questions.filter(([, at], i) => i % 2 === half && answers[i]?.includes(at)).length;
  const first = cases.questions.filter(([, at], i) => answers[i]?.[0] === at).length;
  const mean = (all: number[][]) =>
    (all.reduce((sum, one) => sum + one.length, 0) / all.length).toFixed(1);
  console.info(`\n${model}`);
  console.info(
    `min ${MIN_RELEVANCE}: found ${right(0)}+${right(1)} of ${cases.questions.length}, first ${first}, ` +
      `shown ${mean(answers)}, for unrelated ${mean(
        cases.unrelated.map((question, i) => shown(question, vectorAt(unrelated, i, model))),
      )}`,
  );
  for (const [name, pairs] of [
    ["copies", cases.copies],
    ["different", cases.different],
  ] as const) {
    const vectors = embed(model, pairs.flat(), "memory");
    const verdicts = pairs.map(([first, second], i) => {
      const { store: one, rules: judge } = assistant(model);
      one.keep("bench", first, "fact", first, [], null, null, vectorAt(vectors, 2 * i, model));
      const said = textOf(
        judge,
        "remember",
        { kind: "fact", text: second, said: second },
        vectorAt(vectors, 2 * i + 1, model),
      );
      return said.startsWith("Not kept yet") ? "copy" : "kept";
    });
    console.info(`${name} (${DUPLICATE_SIMILARITY}): ${verdicts.join(" ")}`);
  }
}
