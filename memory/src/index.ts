// The assistant online: one memory that every AI app its user talks to shares,
// at /mcp for apps with a token. The router (iac/src/routes.ts) mounts it at
// /memory; it has no hostname of its own.
//
// The database is the SQLite of one Durable Object, which nothing but this
// code reaches. `Owner` is what the user alone may do. It has no route: only a
// Worker bound to it can call it.
import { DurableObject, WorkerEntrypoint } from "cloudflare:workers";
import { Schema } from "effect";

import { embedder, EMBEDDING } from "./embed";
import { serve } from "./http";
import type { Answer } from "./http";
import { hear } from "./mcp";
import { asked, Copy, Store } from "./store";
import type { App, Asked, Memory as Remembered } from "./store";

export interface Env {
  AI: Ai;
  MEMORY: DurableObjectNamespace<Memory>;
  /** A copy of the memory for each day, kept apart from it. */
  COPIES: R2Bucket;
  /** Whose midnight a day ends at, as an IANA name. */
  TIME_ZONE: string;
  /** Where Cloudflare must keep the database, "eu" or none. Another value is another, empty one. */
  JURISDICTION: string;
}

const hex = (bytes: Uint8Array) =>
  Array.from(bytes, (byte) => byte.toString(16).padStart(2, "0")).join("");

const sha256 = async (text: string) =>
  hex(new Uint8Array(await crypto.subtle.digest("SHA-256", new TextEncoder().encode(text))));

export class Memory extends DurableObject<Env> {
  readonly #store: Store;

  constructor(ctx: DurableObjectState, env: Env) {
    super(ctx, env);
    const { sql } = ctx.storage;
    this.#store = new Store(
      {
        script: (query) => {
          sql.exec(query);
        },
        all: (query, ...values) =>
          sql.exec<Record<string, SqlStorageValue>>(query, ...values).toArray(),
        atomic: (work) => ctx.storage.transactionSync(work),
      },
      { embedding: EMBEDDING, timeZone: env.TIME_ZONE, now: () => Date.now() },
    );
  }

  /** The answer to a message sent with the token of this hash. */
  async hear(hash: string, body: string): Promise<Answer> {
    const app = this.#store.appOf(hash);
    if (app === null) {
      return { status: 401, body: null };
    }
    const answer = await hear(this.#store, embedder(this.env.AI), app, body);
    return answer === null
      ? { status: 202, body: null }
      : { status: 200, body: JSON.stringify(answer) };
  }

  /** Writes today's copy, over an earlier one of the same day, and returns its name. */
  async copy(): Promise<string> {
    const copy = this.#store.copy();
    const name = `${new Date(copy.at).toISOString().slice(0, 10)}.json`;
    await this.env.COPIES.put(name, JSON.stringify(copy), {
      httpMetadata: { contentType: "application/json" },
    });
    return name;
  }

  /** Puts a copy back into an empty memory and returns how many memories it held. */
  async restore(name: string): Promise<number> {
    this.#store.refuseUnlessEmpty();
    const file = await this.env.COPIES.get(name);
    if (file === null) {
      throw new Error(`there is no copy ${name}`);
    }
    const copy = Schema.decodeUnknownSync(Copy)(await file.json());
    const vectors = await embedder(this.env.AI)(copy.memories.map(({ text }) => text));
    this.#store.restore(copy, vectors);
    return copy.memories.length;
  }

  apps(): App[] {
    return this.#store.apps();
  }

  letIn(name: string, hash: string): Asked<void> {
    return asked(() => {
      this.#store.letIn(name, hash);
    });
  }

  shutOut(name: string): Asked<void> {
    return asked(() => {
      this.#store.shutOut(name);
    });
  }

  memories(): Remembered[] {
    return this.#store.memories();
  }

  delete(id: number): Asked<void> {
    return asked(() => {
      this.#store.delete(id);
    });
  }

  notes(): string {
    return this.#store.notes();
  }

  setNotes(notes: string): void {
    this.#store.setNotes(notes);
  }
}

function memoryOf(env: Env) {
  const namespace =
    env.JURISDICTION === "eu" ? env.MEMORY.jurisdiction(env.JURISDICTION) : env.MEMORY;
  return namespace.getByName("memory");
}

export class Owner extends WorkerEntrypoint<Env> {
  async apps(): Promise<App[]> {
    return memoryOf(this.env).apps();
  }

  /** Lets an app in and returns its token, which is kept nowhere. */
  async letIn(name: string): Promise<Asked<string>> {
    const token = `clanka_${hex(crypto.getRandomValues(new Uint8Array(32)))}`;
    const answer = await memoryOf(this.env).letIn(name, await sha256(token));
    return "refused" in answer ? answer : { done: token };
  }

  async shutOut(name: string): Promise<Asked<void>> {
    return memoryOf(this.env).shutOut(name);
  }

  async memories(): Promise<Remembered[]> {
    return memoryOf(this.env).memories();
  }

  async delete(id: number): Promise<Asked<void>> {
    return memoryOf(this.env).delete(id);
  }

  copy() {
    return memoryOf(this.env).copy();
  }

  restore(name: string) {
    return memoryOf(this.env).restore(name);
  }

  notes() {
    return memoryOf(this.env).notes();
  }

  async setNotes(notes: string): Promise<void> {
    await memoryOf(this.env).setNotes(notes);
  }
}

export default {
  fetch: (request, env) =>
    serve(request, async (token, body) => memoryOf(env).hear(await sha256(token), body)),
  // A copy that fails is a failed invocation in the Worker's logs.
  scheduled: async (_controller, env) => {
    await memoryOf(env).copy();
  },
} satisfies ExportedHandler<Env>;
