// The vectors, from Workers AI. bench/recall.ts measures a model and shows
// where its thresholds belong.
import { Schema } from "effect";

import type { Embed } from "./mcp";
import type { Embedding } from "./store";

export const EMBEDDING = {
  model: "@cf/baai/bge-m3",
  minRelevance: 0.4,
  duplicate: 0.87,
} as const satisfies Embedding;

/** Most texts the model takes at once. */
const AT_ONCE = 100;

const Answer = Schema.Struct({ data: Schema.Array(Schema.Array(Schema.Finite)) });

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
      vectors.push(...data.map((vector) => new Float32Array(vector)));
    }
    return vectors;
  };
