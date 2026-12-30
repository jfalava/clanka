// The assistant online: a memory that every AI app its user lets in shares, at
// /<id or alias> for apps with a token. The router (iac/src/routes.ts) mounts
// it at /a; it has no hostname of its own.
//
// A user may have several assistants, each with a memory apart from the others:
// the SQLite of a Durable Object of its own, which nothing but this code
// reaches. One more object holds the assistants and whose token opens which.
// `Owner` is what the user alone may do. It has no route: only a Worker bound
// to it can call it.
import { DurableObject, WorkerEntrypoint } from "cloudflare:workers";
import { Schema } from "effect";

import assistantModule from "./assistant.wasm";
import { asked } from "./database";
import type { Asked, Database } from "./database";
import { Directory } from "./directory";
import type { Assistant, Entry } from "./directory";
import { embedder, EMBEDDING } from "./embed";
import { serve } from "./http";
import type { Answer } from "./http";
import { hear } from "./mcp";
import type { Caller } from "./mcp";
import { Rules } from "./rules";
import { Copy, Store } from "./store";
import type { Memory as Remembered } from "./store";

export interface Env {
  AI: Ai;
  MEMORY: DurableObjectNamespace<Memory>;
  DIRECTORY: DurableObjectNamespace<Assistants>;
  /** A copy of each memory for each day, kept apart from it. */
  COPIES: R2Bucket;
  /** Whose midnight a day ends at, as an IANA name. */
  TIME_ZONE: string;
  /** Where Cloudflare must keep the databases, "eu" or none. Another value is others, empty. */
  JURISDICTION: string;
}

/** An assistant with all it holds, for the user to look at. */
export interface Kept {
  readonly assistant: Assistant;
  readonly notes: string;
  /** Oldest first. */
  readonly memories: Remembered[];
  readonly apps: (Entry & { readonly lastReadAt: number | null })[];
}

const hex = (bytes: Uint8Array) =>
  Array.from(bytes, (byte) => byte.toString(16).padStart(2, "0")).join("");

const sha256 = async (text: string) =>
  hex(new Uint8Array(await crypto.subtle.digest("SHA-256", new TextEncoder().encode(text))));

const databaseOf = ({ storage }: DurableObjectState): Database => ({
  script: (query) => {
    storage.sql.exec(query);
  },
  all: (query, ...values) =>
    storage.sql.exec<Record<string, SqlStorageValue>>(query, ...values).toArray(),
  atomic: (work) => storage.transactionSync(work),
});

/** The one object that holds the assistants. */
export class Assistants extends DurableObject<Env> {
  readonly #directory: Directory;

  constructor(ctx: DurableObjectState, env: Env) {
    super(ctx, env);
    this.#directory = new Directory(databaseOf(ctx), () => Date.now());
  }

  whose(hash: string, key: string) {
    return this.#directory.whose(hash, key);
  }

  assistants(): Assistant[] {
    return this.#directory.assistants();
  }

  assistant(key: string): Asked<Assistant> {
    return asked(() => this.#directory.assistant(key));
  }

  apps(assistant: string): Entry[] {
    return this.#directory.apps(assistant);
  }

  create(id: string, alias: string): Asked<Assistant> {
    return asked(() => this.#directory.create(id, alias));
  }

  rename(key: string, alias: string): Asked<void> {
    return asked(() => {
      this.#directory.rename(key, alias);
    });
  }

  close(key: string): Asked<Assistant> {
    return asked(() => this.#directory.close(key));
  }

  remove(key: string): void {
    this.#directory.remove(key);
  }

  letIn(assistant: string, app: string, hash: string): Asked<void> {
    return asked(() => {
      this.#directory.letIn(assistant, app, hash);
    });
  }

  shutOut(assistant: string, app: string): Asked<void> {
    return asked(() => {
      this.#directory.shutOut(assistant, app);
    });
  }
}

/** What one assistant remembers. */
export class Memory extends DurableObject<Env> {
  readonly #store: Store;
  readonly #rules: Rules;

  constructor(ctx: DurableObjectState, env: Env) {
    super(ctx, env);
    const now = () => Date.now();
    this.#store = new Store(databaseOf(ctx), { embedding: EMBEDDING, now });
    this.#rules = new Rules(assistantModule, {
      store: this.#store,
      timeZone: env.TIME_ZONE,
      now,
    });
  }

  async hear(caller: Caller, body: string): Promise<Answer> {
    const answer = await hear(this.#rules, embedder(this.env.AI), caller, body);
    return answer === null
      ? { status: 202, body: null }
      : { status: 200, body: JSON.stringify(answer) };
  }

  /** Writes today's copy of the assistant `id`, over an earlier one of the day; returns its name. */
  async copy(id: string): Promise<string> {
    const copy = this.#store.copy();
    const name = `${id}/${new Date(copy.at).toISOString().slice(0, 10)}.json`;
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

  delete(id: number): Asked<void> {
    return asked(() => {
      this.#store.delete(id);
    });
  }

  setNotes(notes: string): Asked<void> {
    return asked(() => {
      this.#store.setNotes(notes);
    });
  }

  /** All the page shows of it. */
  look() {
    return {
      notes: this.#store.notes(),
      memories: this.#store.memories(),
      lastReads: this.#store.lastReads(),
    };
  }

  /** Deletes the whole database. */
  async clear(): Promise<void> {
    await this.ctx.storage.deleteAll();
  }
}

const within = <T extends Rpc.DurableObjectBranded>(
  env: Env,
  namespace: DurableObjectNamespace<T>,
) => (env.JURISDICTION === "eu" ? namespace.jurisdiction(env.JURISDICTION) : namespace);

const directoryOf = (env: Env) => within(env, env.DIRECTORY).getByName("directory");
const memoryOf = (env: Env, { id }: Assistant) => within(env, env.MEMORY).getByName(id);

/** Copies every assistant. One that fails doesn't keep the others from theirs. */
async function copyAll(env: Env): Promise<string[]> {
  const assistants = await directoryOf(env).assistants();
  const copies = await Promise.allSettled(
    assistants.map(async (assistant) => memoryOf(env, assistant).copy(assistant.id)),
  );
  const failed = copies.filter((copy) => copy.status === "rejected");
  if (failed.length > 0) {
    throw new AggregateError(
      failed.map(({ reason }) => new Error("a copy failed", { cause: reason })),
      `${failed.length} of ${assistants.length} copies failed`,
    );
  }
  return copies.flatMap((copy) => (copy.status === "fulfilled" ? [copy.value] : []));
}

export class Owner extends WorkerEntrypoint<Env> {
  /** Asks the memory of the assistant at `key`. */
  async #ask<A>(
    key: string,
    ask: (memory: ReturnType<typeof memoryOf>) => Promise<Asked<A>>,
  ): Promise<Asked<A>> {
    const assistant = await directoryOf(this.env).assistant(key);
    return "refused" in assistant ? assistant : ask(memoryOf(this.env, assistant.done));
  }

  async list(): Promise<Assistant[]> {
    return directoryOf(this.env).assistants();
  }

  /** The assistant at `key`, with all it holds. */
  async look(key: string): Promise<Kept | null> {
    const directory = directoryOf(this.env);
    const found = await directory.assistant(key);
    if ("refused" in found) {
      return null;
    }
    const assistant = found.done;
    const [{ notes, memories, lastReads }, apps] = await Promise.all([
      memoryOf(this.env, assistant).look(),
      directory.apps(assistant.id),
    ]);
    return {
      assistant,
      notes,
      memories,
      apps: apps.map((app) => {
        // What an earlier app of this name read is not this one's.
        const read = lastReads.find((one) => one.app === app.name && one.at >= app.createdAt);
        return { ...app, lastReadAt: read?.at ?? null };
      }),
    };
  }

  async create(alias: string): Promise<Asked<Assistant>> {
    return directoryOf(this.env).create(crypto.randomUUID(), alias);
  }

  async rename(assistant: string, alias: string): Promise<Asked<void>> {
    return directoryOf(this.env).rename(assistant, alias);
  }

  /**
   * Deletes an assistant, its apps' tokens and all it remembers. The assistant itself goes last, so
   * that one whose memory couldn't be deleted is still there to try again.
   */
  async remove(assistant: string): Promise<Asked<void>> {
    const directory = directoryOf(this.env);
    const closed = await directory.close(assistant);
    if ("refused" in closed) {
      return closed;
    }
    await memoryOf(this.env, closed.done).clear();
    // By its id: the alias it was asked by may be another's by now.
    await directory.remove(closed.done.id);
    return { done: undefined };
  }

  /** Lets an app in to an assistant and returns its token, which is kept nowhere. */
  async letIn(assistant: string, app: string): Promise<Asked<string>> {
    const token = `clanka_${hex(crypto.getRandomValues(new Uint8Array(32)))}`;
    const answer = await directoryOf(this.env).letIn(assistant, app, await sha256(token));
    return "refused" in answer ? answer : { done: token };
  }

  async shutOut(assistant: string, app: string): Promise<Asked<void>> {
    return directoryOf(this.env).shutOut(assistant, app);
  }

  async delete(assistant: string, id: number): Promise<Asked<void>> {
    return this.#ask(assistant, async (memory) => memory.delete(id));
  }

  async setNotes(assistant: string, notes: string): Promise<Asked<void>> {
    return this.#ask(assistant, async (memory) => memory.setNotes(notes));
  }

  copy(): Promise<string[]> {
    return copyAll(this.env);
  }

  /** Puts the copy called `name` into an empty assistant, whichever assistant it is of. */
  async restore(assistant: string, name: string): Promise<Asked<number>> {
    return this.#ask(assistant, async (memory) => ({ done: await memory.restore(name) }));
  }
}

export default {
  fetch: (request, env) =>
    serve(request, async (token, key, body) => {
      const caller = await directoryOf(env).whose(await sha256(token), key);
      if (caller === null) {
        return { status: 401, body: null };
      }
      const { app, assistant } = caller;
      return memoryOf(env, assistant).hear({ app, assistant: assistant.alias }, body);
    }),
  // A copy that fails is a failed invocation in the Worker's logs.
  scheduled: async (_controller, env) => {
    await copyAll(env);
  },
} satisfies ExportedHandler<Env>;
