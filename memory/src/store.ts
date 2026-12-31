// What one assistant keeps, in a SQLite database of its own: the schema, the
// storage and the copy. The rules are in core/assistant.blood, compiled to
// WebAssembly (memory/wasm, rules.ts), and ask for storage through this class.
//
// The apps' own models word the memories and nobody here sees their chats, so
// it can't check that the user said what an app says they did. It keeps those
// words beside each memory, with the app that sent them, for the user to check.
// What was found somewhere is an inquiry and nothing else, and is always shown
// as found, with where.

import { Schema } from "effect";

import { migrate, number, Refused, string } from "./database";
import type { Database, Row } from "./database";

export const KINDS = ["fact", "preference", "instruction", "decision", "inquiry"] as const;
export type Kind = (typeof KINDS)[number];

export interface Memory {
  readonly id: number;
  readonly kind: Kind;
  readonly text: string;
  readonly said: string;
  readonly app: string;
  readonly sources: readonly string[];
  readonly open: string | null;
  readonly supersededBy: number | null;
  readonly forgottenAt: number | null;
  readonly createdAt: number;
}

/** Everything the user would miss, as a copy holds it. It has no app's token: none gets back in. */
export const Copy = Schema.Struct({
  version: Schema.Literal(1),
  at: Schema.Int,
  notes: Schema.String,
  memories: Schema.Array(
    Schema.Struct({
      id: Schema.Int,
      kind: Schema.Literals(KINDS),
      text: Schema.String,
      said: Schema.String,
      app: Schema.String,
      sources: Schema.Array(Schema.String),
      open: Schema.NullOr(Schema.String),
      supersededBy: Schema.NullOr(Schema.Int),
      forgottenAt: Schema.NullOr(Schema.Int),
      createdAt: Schema.Int,
    }),
  ),
});
export type Copy = typeof Copy.Type;

/** How a memory's or a question's text becomes a vector. */
export interface Embedding {
  /** Named in the database: vectors of two models can't be compared. */
  readonly model: string;
}

export interface Settings {
  readonly embedding: Embedding;
  readonly now: () => number;
}

/** Longest the user's own notes may be. */
const NOTES_LONGEST = 20_000;
const READS_KEPT_MS = 90 * 24 * 60 * 60 * 1000;

/** One step per version. A shipped step never changes; a change is a new one at the end. */
const STEPS = [
  `CREATE TABLE memories (
     -- AUTOINCREMENT: the number of a deleted memory never names another.
     id INTEGER PRIMARY KEY AUTOINCREMENT,
     kind TEXT NOT NULL CHECK (kind IN ('fact', 'preference', 'instruction', 'decision', 'inquiry')),
     text TEXT NOT NULL,
     said TEXT NOT NULL,
     app TEXT NOT NULL,
     sources TEXT NOT NULL DEFAULT '[]' CHECK (json_valid(sources) AND json_type(sources) = 'array'),
     open TEXT,
     superseded_by INTEGER REFERENCES memories(id),
     -- Hidden, not gone. Only the user deletes.
     forgotten_at INTEGER,
     created_at INTEGER NOT NULL,
     CHECK (kind = 'inquiry' OR (sources = '[]' AND open IS NULL)),
     CHECK (superseded_by IS NULL OR forgotten_at IS NULL)
   ) STRICT;

   CREATE TRIGGER memories_immutable
   BEFORE UPDATE OF id, kind, text, said, app, sources, open, created_at ON memories
   BEGIN
     SELECT RAISE(ABORT, 'a memory never changes; another takes its place');
   END;

   CREATE TABLE vectors (
     memory_id INTEGER PRIMARY KEY REFERENCES memories(id) ON DELETE CASCADE,
     embedding BLOB NOT NULL
   ) STRICT;

   CREATE VIRTUAL TABLE memories_fts USING fts5(text, sources, open, content='memories', content_rowid='id');
   CREATE TRIGGER memories_fts_added AFTER INSERT ON memories BEGIN
     INSERT INTO memories_fts(rowid, text, sources, open) VALUES (NEW.id, NEW.text, NEW.sources, NEW.open);
   END;
   CREATE TRIGGER memories_fts_deleted AFTER DELETE ON memories BEGIN
     INSERT INTO memories_fts(memories_fts, rowid, text, sources, open)
     VALUES ('delete', OLD.id, OLD.text, OLD.sources, OLD.open);
   END;

   -- Which memories an app was given, so that a leaked token shows what it read.
   CREATE TABLE reads (
     id INTEGER PRIMARY KEY,
     app TEXT NOT NULL,
     tool TEXT NOT NULL,
     ids TEXT NOT NULL,
     at INTEGER NOT NULL
   ) STRICT;

   CREATE TABLE settings (key TEXT PRIMARY KEY, value TEXT NOT NULL) STRICT;`,
] as const;

const COLUMNS = "id, kind, text, said, app, sources, open, superseded_by, forgotten_at, created_at";

const isKind = (value: unknown): value is Kind => KINDS.some((kind) => kind === value);

function memoryOf(row: Row): Memory {
  const { id, kind, text, said, app, created_at: createdAt } = row;
  if (
    typeof id !== "number" ||
    !isKind(kind) ||
    typeof text !== "string" ||
    typeof said !== "string" ||
    typeof app !== "string" ||
    typeof createdAt !== "number"
  ) {
    throw new TypeError("a row that is no memory");
  }
  const sources: unknown = JSON.parse(string(row.sources) ?? "[]");
  return {
    id,
    kind,
    text,
    said,
    app,
    sources: Array.isArray(sources) ? sources.filter((one) => typeof one === "string") : [],
    open: string(row.open),
    supersededBy: number(row.superseded_by),
    forgottenAt: number(row.forgotten_at),
    createdAt,
  };
}

/** A vector's bytes as SQLite gives them back. */
function vectorOf(value: unknown): Float32Array {
  if (value instanceof ArrayBuffer) {
    return new Float32Array(value);
  }
  if (value instanceof Uint8Array) {
    return new Float32Array(value.slice().buffer);
  }
  throw new TypeError("a vector that is not bytes");
}

const bytesOf = (vector: Float32Array) => new Float32Array(vector).buffer;

export class Store {
  readonly #db: Database;
  readonly #settings: Settings;

  constructor(db: Database, settings: Settings) {
    this.#db = db;
    this.#settings = settings;
    migrate(db, STEPS);
    this.#checkModel();
  }

  /** Vectors of two models can't be compared, so a database keeps to the one it began with. */
  #checkModel(): void {
    const { model } = this.#settings.embedding;
    const kept = this.#setting("model");
    if (kept === null) {
      this.#set("model", model);
    } else if (kept !== model) {
      throw new Error(`the vectors are ${kept}'s, not ${model}'s; embed every memory again`);
    }
  }

  #setting(key: string): string | null {
    return string(this.#db.all("SELECT value FROM settings WHERE key = ?", key)[0]?.value);
  }

  #set(key: string, value: string): void {
    this.#db.all("INSERT OR REPLACE INTO settings (key, value) VALUES (?, ?)", key, value);
  }

  /** Active memories' words, newest first, in one page; sources are read for ranking. */
  active(before: number | null, most: number): Memory[] {
    return this.#db
      .all(
        `SELECT id, kind, text, sources, open, created_at FROM memories
         WHERE superseded_by IS NULL AND forgotten_at IS NULL
           AND id <= coalesce(? - 1, 9223372036854775807)
         ORDER BY id DESC LIMIT ?`,
        before,
        most,
      )
      .map((row) => {
        const { id, kind, text, created_at: createdAt } = row;
        if (
          typeof id !== "number" ||
          !isKind(kind) ||
          typeof text !== "string" ||
          typeof createdAt !== "number"
        ) {
          throw new TypeError("a row that is no memory");
        }
        const sources: unknown = JSON.parse(string(row.sources) ?? "[]");
        return {
          id,
          kind,
          text,
          said: "",
          app: "",
          sources: Array.isArray(sources) ? sources.filter((one) => typeof one === "string") : [],
          open: string(row.open),
          supersededBy: null,
          forgottenAt: null,
          createdAt,
        };
      });
  }

  /** Active memories' ids, kinds and open questions, newest first, in one page. */
  activeBriefs(
    before: number | null,
    most: number,
  ): { readonly id: number; readonly kind: Kind; readonly open: boolean }[] {
    return this.#db
      .all(
        `SELECT id, kind, open FROM memories
         WHERE superseded_by IS NULL AND forgotten_at IS NULL
           AND id <= coalesce(? - 1, 9223372036854775807)
         ORDER BY id DESC LIMIT ?`,
        before,
        most,
      )
      .map((row) => {
        const { id, kind, open } = row;
        if (typeof id !== "number" || !isKind(kind)) {
          throw new TypeError("a row that is no memory");
        }
        return { id, kind, open: typeof open === "string" };
      });
  }

  /** Active memories of `kind` with their vectors, oldest first, in one page. */
  candidates(
    kind: Kind,
    exclude: number | null,
    after: number | null,
    most: number,
  ): { readonly id: number; readonly text: string; readonly vector: Float32Array }[] {
    return this.#db
      .all(
        `SELECT m.id, m.text, v.embedding FROM memories m JOIN vectors v ON v.memory_id = m.id
         WHERE m.kind = ? AND m.superseded_by IS NULL AND m.forgotten_at IS NULL
           AND m.id IS NOT ? AND m.id > ? ORDER BY m.id LIMIT ?`,
        kind,
        exclude,
        after ?? 0,
        most,
      )
      .map((row) => ({
        id: number(row.id) ?? 0,
        text: string(row.text) ?? "",
        vector: vectorOf(row.embedding),
      }));
  }

  /** Active memories' vectors, oldest first, in one page. */
  vectors(
    after: number | null,
    most: number,
  ): { readonly id: number; readonly vector: Float32Array }[] {
    return this.#db
      .all(
        `SELECT m.id, v.embedding FROM memories m JOIN vectors v ON v.memory_id = m.id
         WHERE m.superseded_by IS NULL AND m.forgotten_at IS NULL
           AND m.id > ? ORDER BY m.id LIMIT ?`,
        after ?? 0,
        most,
      )
      .map((row) => ({ id: number(row.id) ?? 0, vector: vectorOf(row.embedding) }));
  }

  /** Keeps what an app noted, with its quote, its vector and what it replaces, all or nothing. */
  keep(
    app: string,
    said: string,
    kind: Kind,
    text: string,
    sources: readonly string[],
    open: string | null,
    replaces: number | null,
    vector: Float32Array,
  ): number {
    return this.#db.atomic(() => {
      const id = number(
        this.#db.all(
          `INSERT INTO memories (kind, text, said, app, sources, open, created_at)
           VALUES (?, ?, ?, ?, ?, ?, ?) RETURNING id`,
          kind,
          text,
          said,
          app,
          JSON.stringify(sources),
          open,
          this.#settings.now(),
        )[0]?.id,
      );
      if (id === null) {
        throw new Error("a memory was written without a number");
      }
      this.#db.all("INSERT INTO vectors (memory_id, embedding) VALUES (?, ?)", id, bytesOf(vector));
      if (replaces !== null) {
        this.#db.all("UPDATE memories SET superseded_by = ? WHERE id = ?", id, replaces);
      }
      return id;
    });
  }

  memory(id: number): Memory {
    const row = this.#db.all(`SELECT ${COLUMNS} FROM memories WHERE id = ?`, id)[0];
    if (row === undefined) {
      throw new Refused(`memory ${id} not found`);
    }
    return memoryOf(row);
  }

  /** Hides a memory, or shows it again. */
  forget(id: number, back: boolean): void {
    this.#db.all(
      "UPDATE memories SET forgotten_at = ? WHERE id = ?",
      back ? null : this.#settings.now(),
      id,
    );
  }

  /** Every memory, those replaced and forgotten too, oldest first. */
  memories(): Memory[] {
    return this.#db.all(`SELECT ${COLUMNS} FROM memories ORDER BY id`).map(memoryOf);
  }

  /**
   * Deletes a memory for good. What it had replaced is left as it was itself: current again, or
   * replaced by the same one, or forgotten.
   */
  delete(id: number): void {
    this.#db.atomic(() => {
      const { supersededBy, forgottenAt } = this.memory(id);
      this.#db.all(
        "UPDATE memories SET superseded_by = ?, forgotten_at = ? WHERE superseded_by = ?",
        supersededBy,
        forgottenAt,
        id,
      );
      this.#db.all("DELETE FROM memories WHERE id = ?", id);
    });
  }

  /** Notes in the write log which memories an app was given. */
  read(app: string, tool: string, ids: readonly number[]): void {
    const now = this.#settings.now();
    this.#db.atomic(() => {
      this.#db.all(
        "INSERT INTO reads (app, tool, ids, at) VALUES (?, ?, ?, ?)",
        app,
        tool,
        JSON.stringify(ids),
        now,
      );
      this.#db.all("DELETE FROM reads WHERE at < ?", now - READS_KEPT_MS);
    });
  }

  /** The app and the words a memory came from. */
  said(id: number): { readonly app: string; readonly text: string }[] {
    const row = this.#db.all("SELECT app, said FROM memories WHERE id = ?", id)[0];
    return row === undefined ? [] : [{ app: string(row.app) ?? "", text: string(row.said) ?? "" }];
  }

  copy(): Copy {
    return this.#db.atomic(() => ({
      version: 1,
      at: this.#settings.now(),
      notes: this.notes(),
      memories: this.memories(),
    }));
  }

  /** Puts a copy back, numbers and all, where nothing is kept yet. */
  restore(copy: Copy, vectors: readonly Float32Array[]): void {
    this.#db.atomic(() => {
      this.refuseUnlessEmpty();
      copy.memories.forEach((memory, index) => {
        const vector = vectors[index];
        if (vector === undefined) {
          throw new Error(`memory ${memory.id} has no vector`);
        }
        this.#db.all(
          `INSERT INTO memories (id, kind, text, said, app, sources, open, forgotten_at, created_at)
           VALUES (?, ?, ?, ?, ?, ?, ?, ?, ?)`,
          memory.id,
          memory.kind,
          memory.text,
          memory.said,
          memory.app,
          JSON.stringify(memory.sources),
          memory.open,
          memory.forgottenAt,
          memory.createdAt,
        );
        this.#db.all(
          "INSERT INTO vectors (memory_id, embedding) VALUES (?, ?)",
          memory.id,
          bytesOf(vector),
        );
      });
      // What took a memory's place has a higher number, so it is only there now.
      for (const { id, supersededBy } of copy.memories) {
        if (supersededBy !== null) {
          this.#db.all("UPDATE memories SET superseded_by = ? WHERE id = ?", supersededBy, id);
        }
      }
      this.setNotes(copy.notes);
    });
  }

  refuseUnlessEmpty(): void {
    if (this.notes() !== "" || this.#db.all("SELECT 1 FROM memories LIMIT 1").length > 0) {
      throw new Refused("something is kept here already; a copy goes back into an empty memory");
    }
  }

  /** The user's own notes to every app. */
  notes(): string {
    return this.#setting("notes") ?? "";
  }

  setNotes(notes: string): void {
    if (notes.length > NOTES_LONGEST) {
      throw new Refused(`the notes are over ${NOTES_LONGEST} characters`);
    }
    this.#set("notes", notes);
  }

  /** When each app last asked for the context or a memory, in the days that is known for. */
  lastReads(): { readonly app: string; readonly at: number }[] {
    return this.#db.all("SELECT app, max(at) AS at FROM reads GROUP BY app").map((row) => ({
      app: string(row.app) ?? "",
      at: number(row.at) ?? 0,
    }));
  }
}
