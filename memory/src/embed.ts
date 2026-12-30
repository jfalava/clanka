// The vectors, from Workers AI. bench/recall.ts measures a model against the
// rules in core/assistant.blood.
import { Schema } from "effect";

import type { Embed } from "./mcp";
import type { Embedding } from "./store";

export const EMBEDDING = {
  model: "@cf/baai/bge-m3",
} as const satisfies Embedding;

/** How many numbers bge-m3 answers; any other count is a broken answer. */
const DIMENSIONS = 1024;
/** Most texts the model takes at once. */
const AT_ONCE = 100;

const Answer = Schema.Struct({ data: Schema.Array(Schema.Array(Schema.Finite)) });

/** One vector the model answered, refused when it has another size. */
export function answerVector(vector: readonly number[]): Float32Array {
  if (vector.length !== DIMENSIONS) {
    throw new Error(`${EMBEDDING.model} answered ${vector.length} numbers, not ${DIMENSIONS}`);
  }
  return new Float32Array(vector);
}

export const embedder =
  (ai: Ai): Embed =>
  async (texts) => {
    const vectors: Float32Array[] = [];
    for (let at = 0; at < texts.length; at += AT_ONCE) {
      const text = texts.slice(at, at + AT_ONCE);
      const answer: unknown = await ai.run(EMBEDDING.model, { text });
      const { data } = Schema.decodeUnknownSync(Answer)(answer);
      if (data.length !== text.length) {
        throw new Error(`${data.length} vectors for ${text.length} texts`);
      }
      vectors.push(...data.map(answerVector));
    }
    return vectors;
  };
