import { DatabaseSync } from "node:sqlite";

import type { Database } from "../src/database";

/** SQLite as the store takes it, in memory. */
export function database(): Database & { readonly raw: DatabaseSync } {
  const raw = new DatabaseSync(":memory:");
  let inside = false;
  return {
    raw,
    all: (sql, ...values) =>
      raw
        .prepare(sql)
        .all(
          ...values.map((value) => (value instanceof ArrayBuffer ? new Uint8Array(value) : value)),
        ),
    script: (sql) => {
      raw.exec(sql);
    },
    atomic: (work) => {
      if (inside) {
        return work();
      }
      inside = true;
      raw.exec("BEGIN IMMEDIATE");
      try {
        const done = work();
        raw.exec("COMMIT");
        return done;
      } catch (error) {
        raw.exec("ROLLBACK");
        throw error;
      } finally {
        inside = false;
      }
    },
  };
}

/** Texts are alike by the words they share: one dimension a word, in the order first seen. */
export function byWords() {
  const seen: string[] = [];
  return async (texts: readonly string[]) =>
    texts.map((text) => {
      const vector = new Float32Array(256);
      for (const word of text.toLowerCase().match(/\p{L}+/gu) ?? []) {
        if (!seen.includes(word)) {
          seen.push(word);
        }
        vector[seen.indexOf(word)] = 1;
      }
      return vector;
    });
}
