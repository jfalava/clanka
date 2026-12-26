import { DatabaseSync } from "node:sqlite";

import type { Database } from "../src/store";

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
