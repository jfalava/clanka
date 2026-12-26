// Measures how well a Workers AI model brings up what was kept, with the store
// itself: `bun bench/recall.ts`. It calls the models through the
// `cf` CLI, signed in, and costs a fraction of a cent. Run it before changing
// EMBEDDING in src/embed.ts, and take the thresholds from what it prints.
//
// Questions alternate between a half to pick a threshold on and a half that
// shows whether it holds for others.
import { execFileSync } from "node:child_process";
import { readFileSync } from "node:fs";

import { Schema } from "effect";

import { EMBEDDING } from "../src/embed";
import { Store } from "../src/store";
import { database } from "../test/database";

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

function likeness(a: Float32Array | undefined, b: Float32Array | undefined): number {
  const dot = (x: Float32Array, y: Float32Array) =>
    x.reduce((sum, v, i) => sum + v * (y[i] ?? 0), 0);
  return a && b ? dot(a, b) / Math.sqrt(dot(a, a) * dot(b, b)) : 0;
}

for (const model of MODELS) {
  const memories = embed(model, cases.memories, "memory");
  const questions = embed(
    model,
    cases.questions.map(([question]) => question),
    "question",
  );
  const unrelated = embed(model, cases.unrelated, "question");
  console.info(`\n${model}`);
  for (const minRelevance of [
    0.1, 0.15, 0.2, 0.25, 0.3, 0.35, 0.4, 0.45, 0.5, 0.55, 0.6, 0.65, 0.7, 0.75, 0.8,
  ]) {
    const store = new Store(database(), {
      embedding: { model, minRelevance, duplicate: 2 },
      timeZone: "UTC",
      now: () => 0,
    });
    cases.memories.forEach((text, i) => {
      store.keep("bench", { kind: "fact", text, said: text }, memories[i] ?? new Float32Array());
    });
    const shown = (question: string, vector: Float32Array | undefined) =>
      store.search(question, vector ?? new Float32Array()).map(({ id }) => id - 1);
    const answers = cases.questions.map(([question], i) => shown(question, questions[i]));
    const right = (half: number) =>
      cases.questions.filter(([, at], i) => i % 2 === half && answers[i]?.includes(at)).length;
    const first = cases.questions.filter(([, at], i) => answers[i]?.[0] === at).length;
    const mean = (all: number[][]) =>
      (all.reduce((sum, one) => sum + one.length, 0) / all.length).toFixed(1);
    console.info(
      `min ${minRelevance}: found ${right(0)}+${right(1)} of ${cases.questions.length}, first ${first}, ` +
        `shown ${mean(answers)}, for unrelated ${mean(cases.unrelated.map((question, i) => shown(question, unrelated[i])))}`,
    );
  }
  for (const [name, pairs] of [
    ["copies", cases.copies],
    ["different", cases.different],
  ] as const) {
    const vectors = embed(model, pairs.flat(), "memory");
    const all = pairs.map((_, i) => likeness(vectors[2 * i], vectors[2 * i + 1]).toFixed(3));
    console.info(`${name}: ${all.join(" ")}`);
  }
}
