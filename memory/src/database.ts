// What the assistants' directory and an assistant's memory share: SQLite, its schema's steps, and how
// something is refused.

export type Value = string | number | null | ArrayBuffer;
export type Row = Record<string, Value | bigint | Uint8Array>;

/** The part of SQLite this needs: a Durable Object's in the Worker, node:sqlite in the tests. */
export interface Database {
  all: (sql: string, ...values: Value[]) => Row[];
  /** Runs several statements. */
  script: (sql: string) => void;
  /** Runs `work` in a transaction, undone when it throws. */
  atomic: <A>(work: () => A) => A;
}

export const number = (value: unknown) => (typeof value === "number" ? value : null);
export const string = (value: unknown) => (typeof value === "string" ? value : null);

/**
 * Takes the database through the steps it hasn't had. A step that shipped never changes; a change
 * is a new one at the end.
 */
export function migrate(db: Database, steps: readonly string[]): void {
  db.atomic(() => {
    db.all("CREATE TABLE IF NOT EXISTS schema (version INTEGER NOT NULL) STRICT");
    const at = number(db.all("SELECT max(version) AS version FROM schema")[0]?.version) ?? 0;
    if (at > steps.length) {
      throw new Error(`the database has schema ${at}, newer than ${steps.length}`);
    }
    steps.slice(at).forEach((step, index) => {
      db.script(step);
      db.all("INSERT INTO schema (version) VALUES (?)", at + index + 1);
    });
  });
}

/** Something that won't be done, worded for the model or the user who asked. */
export class Refused extends Error {
  override readonly name = "Refused";
}

/**
 * What came of something the user asked for. A Refused loses its class on the way to another
 * Worker, so it goes there as a value; any other error is still thrown.
 */
export type Asked<A> = { readonly done: A } | { readonly refused: string };

export function asked<A>(work: () => A): Asked<A> {
  try {
    return { done: work() };
  } catch (error) {
    if (error instanceof Refused) {
      return { refused: error.message };
    }
    throw error;
  }
}
