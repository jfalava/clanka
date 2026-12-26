import { readFileSync } from "node:fs";
import { DatabaseSync } from "node:sqlite";

import { Schema } from "effect";
import { afterEach, beforeAll, expect, test, vi } from "vitest";

import { asked } from "../../memory/src/database";
import { Directory } from "../../memory/src/directory";
import { Store } from "../../memory/src/store";
import { database } from "../../memory/test/database";
import { Assistant, EventsPage, Forbidden, Kept, Overview } from "../src/api";
import worker from "../src/worker";
import type { Env, MemoryOwner } from "../src/worker";

const TEAM = "team.cloudflareaccess.com";
const AUD = "console-aud";
const NOW = Date.now();
const DAY_MS = 24 * 60 * 60 * 1000;
const INSTALL_A = "a".repeat(32);
const INSTALL_B = "b".repeat(32);

// A key pair standing in for the Access team's, published at its certs URL.
let keys: CryptoKeyPair;
let jwk: JsonWebKey & { kid: string; alg: string };

beforeAll(async () => {
  keys = await crypto.subtle.generateKey(
    {
      name: "RSASSA-PKCS1-v1_5",
      modulusLength: 2048,
      publicExponent: new Uint8Array([1, 0, 1]),
      hash: "SHA-256",
    },
    true,
    ["sign", "verify"],
  );
  jwk = { ...(await crypto.subtle.exportKey("jwk", keys.publicKey)), kid: "k1", alg: "RS256" };
});

const realFetch = globalThis.fetch;
afterEach(() => {
  globalThis.fetch = realFetch;
});

const base64url = (bytes: Uint8Array) =>
  btoa(String.fromCharCode(...bytes))
    .replaceAll("+", "-")
    .replaceAll("/", "_")
    .replace(/=+$/, "");
const encode = (value: unknown) => base64url(new TextEncoder().encode(JSON.stringify(value)));

/** The claims of an Access token that the hub checks. */
interface Claims {
  aud: string[];
  iss: string;
  exp: number;
  email?: string;
}

const sign = async (claims: Claims, signer = keys.privateKey) => {
  const content = `${encode({ alg: "RS256", kid: "k1", typ: "JWT" })}.${encode(claims)}`;
  const signature = await crypto.subtle.sign(
    "RSASSA-PKCS1-v1_5",
    signer,
    new TextEncoder().encode(content),
  );
  return `${content}.${base64url(new Uint8Array(signature))}`;
};

// The API's answers, read with the Schemas the page reads them with.
const overview = Schema.decodeUnknownSync(Overview);
const page = Schema.decodeUnknownSync(EventsPage);

const valid = () =>
  sign({ aud: [AUD], iss: `https://${TEAM}`, exp: NOW / 1000 + 600, email: "hello@jfa.dev" });

/** SQLite with the endpoint's real schema, behind the part of D1 the hub uses. */
function console_() {
  const db = new DatabaseSync(":memory:");
  db.exec(readFileSync(`${import.meta.dirname}/../../ingest/migrations/0001_events.sql`, "utf8"));
  const statement = (sql: string, values: Array<string | number | null>) => ({
    bind: (...bound: Array<string | number | null>) => statement(sql, bound),
    all: async () => ({ results: db.prepare(sql).all(...values) }),
  });
  const assets = vi.fn<(request: Request) => Promise<Response>>(
    async () => new Response("<html>console</html>"),
  );
  // SAFETY: a test double. The hub calls only `prepare`, `bind` and `all` on DB and `fetch`
  // on ASSETS; a call to anything else fails the test.
  // oxlint-disable-next-line quality/no-chained-type-assertions -- `as Env` alone fails TS2352, and a full D1Database fake is not worth it.
  const env = {
    DB: { prepare: (sql: string) => statement(sql, []) },
    ASSETS: { fetch: assets },
    ACCESS_TEAM_DOMAIN: TEAM,
    ACCESS_AUD: AUD,
  } as unknown as Env;

  globalThis.fetch = vi.fn<(input: RequestInfo | URL) => Promise<Response>>(async (input) =>
    (input instanceof Request ? input.url : input.toString()) ===
    `https://${TEAM}/cdn-cgi/access/certs`
      ? Response.json({ keys: [jwk] })
      : new Response("unexpected fetch", { status: 500 }),
  );

  let id = 0;
  const add = (fields: {
    sender?: string;
    install?: string;
    at: number;
    event: string;
    error?: string;
    ms?: number;
    name?: string;
  }) => {
    id += 1;
    db.prepare(
      `INSERT INTO events (received_at, sender, install, digest, at, event, host, version, os, arch,
                           name, error, ms, body)
       VALUES (?, ?, ?, ?, ?, ?, 'mcp', '0.1.5', 'macos', 'aarch64', ?, ?, ?, ?)`,
    ).run(
      fields.at,
      fields.sender ?? "jfalava-mac-mini",
      fields.install ?? INSTALL_A,
      String(id).padStart(32, "0"),
      fields.at,
      fields.event,
      fields.name ?? null,
      fields.error ?? null,
      fields.ms ?? null,
      JSON.stringify({ event: fields.event }),
    );
  };

  const get = async (path: string, assertion: string | null) => {
    const response = await worker.fetch(
      new Request(`https://clanka.jfa.dev${path}`, {
        headers: assertion === null ? {} : { "Cf-Access-Jwt-Assertion": assertion },
      }),
      env,
    );
    return { status: response.status, body: await response.json<unknown>() };
  };
  return { env, assets, add, get };
}

test("the API answers only requests Access signed for this application", async () => {
  const { get } = console_();
  const other = await crypto.subtle.generateKey(
    {
      name: "RSASSA-PKCS1-v1_5",
      modulusLength: 2048,
      publicExponent: new Uint8Array([1, 0, 1]),
      hash: "SHA-256",
    },
    true,
    ["sign"],
  );
  const claims = { aud: [AUD], iss: `https://${TEAM}`, exp: NOW / 1000 + 600 };

  expect((await get("/telemetry/api/overview?days=7", await valid())).status).toBe(200);
  for (const assertion of [
    null,
    "not.a.jwt",
    await sign({ ...claims, aud: ["another-app"] }),
    await sign({ ...claims, iss: "https://other.cloudflareaccess.com" }),
    await sign({ ...claims, exp: NOW / 1000 - 600 }),
    await sign(claims, other.privateKey),
  ]) {
    expect(await get("/telemetry/api/overview?days=7", assertion)).toEqual({
      status: 403,
      body: Forbidden.make({ error: "Sign in through Cloudflare Access." }),
    });
  }
});

test("without an Access application the API refuses everything", async () => {
  const { env, get } = console_();
  env.ACCESS_AUD = "";
  expect((await get("/telemetry/api/overview?days=7", await valid())).status).toBe(503);
});

test("the page's files come from ASSETS; the telemetry is only read", async () => {
  const { assets, env } = console_();
  const response = await worker.fetch(new Request("https://clanka.jfa.dev/telemetry/"), env);
  expect(await response.text()).toBe("<html>console</html>");
  expect(assets).toHaveBeenCalledTimes(1);

  const post = await worker.fetch(
    new Request("https://clanka.jfa.dev/telemetry/api/events?days=7", {
      method: "POST",
      headers: { "Cf-Access-Jwt-Assertion": await valid() },
    }),
    env,
  );
  expect(post.status).toBe(405);
});

test("the overview counts the period and filters it asks for", async () => {
  const { add, get } = console_();
  add({ at: NOW - 1000, event: "memory_pass", name: "reflect", ms: 100 });
  add({ at: NOW - 2000, event: "memory_pass", name: "reflect", ms: 300, error: "llm" });
  add({
    at: NOW - 3000,
    event: "open",
    install: INSTALL_B,
    sender: "jfalava-oci-box",
  });
  add({ at: NOW - 3 * DAY_MS, event: "command", name: "doctor.log", ms: 40 });
  // Older than the longest period asked for below: left out.
  add({ at: NOW - 10 * DAY_MS, event: "command", name: "doctor.log", error: "io" });

  const week = overview((await get("/telemetry/api/overview?days=7", await valid())).body);
  expect(week.totals).toMatchObject({ events: 4, errors: 1, installs: 2, senders: 2 });
  expect(week.byEvent).toEqual([
    { event: "memory_pass", detail: "reflect", count: 2, errors: 1, avgMs: 200 },
    { event: "command", detail: "doctor.log", count: 1, errors: 0, avgMs: 40 },
    { event: "open", detail: null, count: 1, errors: 0, avgMs: null },
  ]);
  expect(week.byError).toEqual([
    { event: "memory_pass", error: "llm", count: 1, lastAt: NOW - 2000 },
  ]);
  expect(week.installs.map((row) => [row.install, row.events])).toEqual([
    [INSTALL_A, 3],
    [INSTALL_B, 1],
  ]);
  // The menus list every sender and kind kept, whatever the period.
  expect(week.senders).toEqual(["jfalava-mac-mini", "jfalava-oci-box"]);
  expect(week.events).toEqual(["command", "memory_pass", "open"]);

  const day = overview(
    (await get("/telemetry/api/overview?days=1&sender=jfalava-mac-mini&errors=only", await valid()))
      .body,
  );
  expect(day.totals).toMatchObject({ events: 1, errors: 1, installs: 1, senders: 1 });
});

test("events come newest first, a page at a time", async () => {
  const { add, get } = console_();
  // Received oldest last, as a batch sent late would be; two share a time.
  for (let index = 0; index < 55; index += 1) {
    add({ at: NOW - Math.min(index, 53) * 1000, event: "recall" });
  }
  const first = page((await get("/telemetry/api/events?days=1", await valid())).body);
  expect(first.events).toHaveLength(50);
  expect(first.events[0]?.at).toBe(NOW);
  expect(JSON.parse(first.events[0]?.body ?? "")).toEqual({ event: "recall" });

  const second = page(
    (await get(`/telemetry/api/events?days=1&before=${first.next}`, await valid())).body,
  );
  expect(second.events).toHaveLength(5);
  expect(second.next).toBeNull();
  const seen = [...first.events, ...second.events].map((event) => event.id);
  expect(new Set(seen).size).toBe(55);
  expect(second.events.at(-1)?.at).toBe(NOW - 53 * 1000);
});

/** The real directory and a real store for each assistant, answering as the memory's `Owner` does. */
function memory() {
  const directory = new Directory(database(), () => NOW);
  const stores = new Map<string, Store>();
  let made = 0;
  const storeOf = (key: string) => {
    const { id } = directory.assistant(key);
    const store =
      stores.get(id) ??
      new Store(database(), {
        embedding: { model: "none", minRelevance: 0, duplicate: 2 },
        timeZone: "Europe/Madrid",
        now: () => NOW,
      });
    stores.set(id, store);
    return store;
  };
  const owner: MemoryOwner = {
    list: async () => directory.assistants(),
    look: async (key) => {
      const found = asked(() => directory.assistant(key));
      return "refused" in found
        ? null
        : {
            assistant: found.done,
            notes: storeOf(key).notes(),
            memories: storeOf(key).memories(),
            apps: directory.apps(key).map((app) => ({ ...app, lastReadAt: null })),
          };
    },
    create: async (alias) =>
      asked(() => {
        made += 1;
        return directory.create(`0000000${made}-0000-4000-8000-000000000000`, alias);
      }),
    rename: async (key, alias) => asked(() => directory.rename(key, alias)),
    remove: async (key) => asked(() => directory.remove(key)),
    delete: async (key, id) => asked(() => storeOf(key).delete(id)),
    setNotes: async (key, notes) => asked(() => storeOf(key).setNotes(notes)),
    letIn: async (key, name) =>
      asked(() => {
        directory.letIn(key, name, `${key} ${name}`);
        return `token of ${name}`;
      }),
    shutOut: async (key, name) => asked(() => directory.shutOut(key, name)),
  };
  return { storeOf, owner };
}

const list = Schema.decodeUnknownSync(Schema.Array(Assistant));
const look = Schema.decodeUnknownSync(Schema.NullOr(Kept));
const json = Schema.decodeUnknownSync(Schema.fromJsonString(Schema.Unknown));

test("the hub changes the assistant it names, and no other", async () => {
  const { env, get } = console_();
  const { storeOf, owner } = memory();
  env.MEMORY = owner;

  const change = async (method: string, path: string, body?: object, site = "same-origin") => {
    const response = await worker.fetch(
      new Request(`https://clanka.jfa.dev/telemetry/api/assistants${path}`, {
        method,
        body: body === undefined ? null : JSON.stringify(body),
        headers: {
          "Cf-Access-Jwt-Assertion": await valid(),
          "Content-Type": "application/json",
          "Sec-Fetch-Site": site,
        },
      }),
      env,
    );
    const text = await response.text();
    return { status: response.status, body: text === "" ? null : json(text) };
  };
  const all = async () => list((await get("/telemetry/api/assistants", await valid())).body);
  const read = async (key: string) =>
    look((await get(`/telemetry/api/assistants/${key}`, await valid())).body);

  expect(await all()).toEqual([]);
  for (const alias of ["home", "work"]) {
    expect(await change("POST", "", { alias })).toMatchObject({ status: 200, body: { alias } });
    storeOf(alias).keep(
      "puck",
      { kind: "decision", text: `The boat, ${alias}`, said: "el barco" },
      new Float32Array([1]),
    );
  }
  const [home, work] = await all();
  if (home === undefined || work === undefined) {
    throw new Error("two assistants were made");
  }
  const before = await read("home");
  expect(before).toMatchObject({ assistant: home, memories: [{ text: "The boat, home" }] });
  expect(await read(home.id)).toEqual(before);
  expect(await read("none")).toBeNull();

  // Another site's page has the user's Access session too.
  for (const site of ["cross-site", "same-site", "none"]) {
    expect((await change("DELETE", `/${work.id}`, undefined, site)).status).toBe(403);
    expect((await change("POST", "", { alias: "evil" }, site)).status).toBe(403);
    expect((await change("POST", `/${work.id}/apps`, { name: "evil" }, site)).status).toBe(403);
  }
  expect(await all()).toHaveLength(2);
  expect(await change("POST", `/${work.id}/apps`, { name: "claude-ai" })).toEqual({
    status: 200,
    body: { token: "token of claude-ai" },
  });
  expect(await change("POST", `/${work.id}/apps`, { name: "claude-ai" })).toMatchObject({
    status: 409,
    body: { error: "claude-ai has a token already; revoke it first to make another" },
  });
  expect((await change("PUT", `/${work.id}/notes`, { notes: "Keep it short." })).status).toBe(204);
  expect((await change("DELETE", `/${work.id}/memories/first`)).status).toBe(400);
  // Both have a memory 1.
  expect((await change("DELETE", `/${work.id}/memories/1`)).status).toBe(204);
  expect(await change("DELETE", `/${work.id}/memories/1`)).toMatchObject({
    status: 409,
    body: { error: "memory 1 not found" },
  });
  expect(await change("PUT", `/${work.id}/alias`, { alias: "home" })).toMatchObject({
    status: 409,
    body: { error: "there is an assistant home already" },
  });
  expect((await change("PUT", `/${work.id}/alias`, { alias: "office" })).status).toBe(204);
  expect(await read("work")).toBeNull();
  expect(await read(work.id)).toEqual({
    assistant: { ...work, alias: "office" },
    notes: "Keep it short.",
    memories: [],
    apps: [{ name: "claude-ai", createdAt: NOW, lastReadAt: null }],
  });
  expect((await change("DELETE", `/${work.id}/apps/claude-ai`)).status).toBe(204);
  expect((await change("DELETE", `/${work.id}`)).status).toBe(204);
  expect(await all()).toEqual([home]);
  expect(await read("home")).toEqual(before);
});

test("without assistants, or with one that fails, the page is told which", async () => {
  const { env, get } = console_();
  expect(await get("/telemetry/api/assistants", await valid())).toMatchObject({
    status: 404,
    body: { _tag: "NoMemory" },
  });
  env.MEMORY = { ...memory().owner, list: () => Promise.reject(new Error("Dad's boat")) };
  const failed = await get("/telemetry/api/assistants", await valid());
  expect(failed).toMatchObject({ status: 503, body: { _tag: "Unavailable" } });
  expect(JSON.stringify(failed)).not.toContain("boat");
  // And nobody gets to it without Access.
  expect((await get("/telemetry/api/assistants", null)).status).toBe(403);
});
