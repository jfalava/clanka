// The user's assistants and the apps let in to each. What an assistant remembers is in a database
// of its own (store.ts), so nothing here or there can mix two of them up: a token opens one
// assistant, and only at that one's address.

import { migrate, number, Refused, string } from "./database";
import type { Database, Row } from "./database";

export interface Assistant {
  /** A UUID that never changes. It names the database and is an address that outlives renames. */
  readonly id: string;
  /** What the user calls it, and an address too while it is called that. */
  readonly alias: string;
  readonly createdAt: number;
}

/** An app let in, without its token's hash. */
export interface Entry {
  readonly name: string;
  readonly createdAt: number;
}

const NAME = /^[a-z0-9-]{1,40}$/;
const UUID = /^[0-9a-f]{8}(?:-[0-9a-f]{4}){3}-[0-9a-f]{12}$/;

const STEPS = [
  `CREATE TABLE assistants (
     id TEXT PRIMARY KEY,
     alias TEXT NOT NULL UNIQUE,
     created_at INTEGER NOT NULL
   ) STRICT;

   -- Only the hash of a token is kept.
   CREATE TABLE apps (
     hash TEXT PRIMARY KEY,
     assistant TEXT NOT NULL REFERENCES assistants(id),
     name TEXT NOT NULL,
     created_at INTEGER NOT NULL,
     UNIQUE (assistant, name)
   ) STRICT;`,
] as const;

const checkName = (what: string, name: string) => {
  if (!NAME.test(name)) {
    throw new Refused(`${what} is 1 to 40 lowercase letters, digits and hyphens`);
  }
};

const assistantOf = (row: Row): Assistant => ({
  id: string(row.id) ?? "",
  alias: string(row.alias) ?? "",
  createdAt: number(row.created_at) ?? 0,
});

export class Directory {
  readonly #db: Database;
  readonly #now: () => number;

  constructor(db: Database, now: () => number) {
    this.#db = db;
    this.#now = now;
    migrate(db, STEPS);
  }

  /** Oldest first. */
  assistants(): Assistant[] {
    return this.#db
      .all("SELECT id, alias, created_at FROM assistants ORDER BY created_at, alias")
      .map(assistantOf);
  }

  /** The assistant whose id or alias `key` is. No alias looks like an id, so it is one at most. */
  assistant(key: string): Assistant {
    const row = this.#db.all(
      "SELECT id, alias, created_at FROM assistants WHERE id = ? OR alias = ?",
      key,
      key,
    )[0];
    if (row === undefined) {
      throw new Refused(`there is no assistant ${key}`);
    }
    return assistantOf(row);
  }

  #checkAlias(alias: string): void {
    checkName("An alias", alias);
    if (UUID.test(alias)) {
      throw new Refused("an alias can't look like an assistant's id");
    }
    if (this.#db.all("SELECT 1 FROM assistants WHERE alias = ?", alias).length > 0) {
      throw new Refused(`there is an assistant ${alias} already`);
    }
  }

  create(id: string, alias: string): Assistant {
    this.#checkAlias(alias);
    this.#db.all(
      "INSERT INTO assistants (id, alias, created_at) VALUES (?, ?, ?)",
      id,
      alias,
      this.#now(),
    );
    return this.assistant(id);
  }

  /** Gives it another alias. The old one leads nowhere from then on, and is free to take. */
  rename(key: string, alias: string): void {
    const assistant = this.assistant(key);
    if (assistant.alias === alias) {
      return;
    }
    this.#checkAlias(alias);
    this.#db.all("UPDATE assistants SET alias = ? WHERE id = ?", alias, assistant.id);
  }

  /** Shuts every app out of an assistant: the first part of deleting it. */
  close(key: string): Assistant {
    const assistant = this.assistant(key);
    this.#db.all("DELETE FROM apps WHERE assistant = ?", assistant.id);
    return assistant;
  }

  /** The last part, once what it remembered is gone. */
  remove(key: string): void {
    this.#db.atomic(() => {
      const { id } = this.close(key);
      this.#db.all("DELETE FROM assistants WHERE id = ?", id);
    });
  }

  apps(key: string): Entry[] {
    return this.#db
      .all(
        "SELECT name, created_at FROM apps WHERE assistant = ? ORDER BY name",
        this.assistant(key).id,
      )
      .map((row) => ({ name: string(row.name) ?? "", createdAt: number(row.created_at) ?? 0 }));
  }

  letIn(key: string, name: string, hash: string): void {
    checkName("An app's name", name);
    if (this.apps(key).some((app) => app.name === name)) {
      throw new Refused(`${name} has a token already; revoke it first to make another`);
    }
    this.#db.all(
      "INSERT INTO apps (hash, assistant, name, created_at) VALUES (?, ?, ?, ?)",
      hash,
      this.assistant(key).id,
      name,
      this.#now(),
    );
  }

  shutOut(key: string, name: string): void {
    const gone = this.#db.all(
      "DELETE FROM apps WHERE assistant = ? AND name = ? RETURNING name",
      this.assistant(key).id,
      name,
    );
    if (gone.length === 0) {
      throw new Refused(`no app called ${name} is let in`);
    }
  }

  /** The app whose token has this hash, if the assistant it opens is the one at `key`. */
  whose(hash: string, key: string): { readonly app: string; readonly assistant: Assistant } | null {
    const row = this.#db.all(
      `SELECT apps.name AS app, assistants.id, alias, assistants.created_at
       FROM apps JOIN assistants ON assistants.id = apps.assistant
       WHERE hash = ? AND (assistants.id = ? OR alias = ?)`,
      hash,
      key,
      key,
    )[0];
    const app = string(row?.app);
    return row === undefined || app === null ? null : { app, assistant: assistantOf(row) };
  }
}
