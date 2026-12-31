// The assistant's rules, from core/assistant.blood compiled to WebAssembly
// (memory/wasm). This side answers the storage, the clock and the vectors the
// module asks for; the module answers every tool and every refusal.
import { Schema } from "effect";

import { Refused } from "./database";
import { KINDS } from "./store";
import type { Kind, Memory, Store } from "./store";

/** The storage, clock and time zone one assistant's rules read through. */
export interface RuleHost {
  readonly store: Store;
  /** Whose midnight a day ends at. */
  readonly timeZone: string;
  readonly now: () => number;
}

/** What the module's protocol answered for a method other than `tools/call`. */
export type ProtocolReply =
  | { readonly kind: "result"; readonly json: string }
  | { readonly kind: "error"; readonly code: number; readonly message: string }
  | { readonly kind: "none" };

/** What a tool answered: the text to embed, its result, or a protocol error. */
export type ToolsReply =
  | { readonly kind: "embed"; readonly text: string }
  | { readonly kind: "result"; readonly json: string; readonly refusal: string }
  | { readonly kind: "error"; readonly code: number; readonly message: string };

interface WasmExports {
  readonly memory: WebAssembly.Memory;
  readonly __wasm_call_ctors: (() => void) | undefined;
  readonly blood_alloc: (size: number, align: number) => number;
  readonly blood_free: (pointer: number, size: number) => void;
  readonly clanka_call: (
    request: number,
    requestLen: number,
    out: number,
    outLen: number,
  ) => number;
}

const Answer = Schema.Union([
  Schema.Struct({ kind: Schema.Literal("result"), json: Schema.String, refusal: Schema.String }),
  Schema.Struct({ kind: Schema.Literal("result"), json: Schema.String }),
  Schema.Struct({ kind: Schema.Literal("embed"), text: Schema.String }),
  Schema.Struct({ kind: Schema.Literal("error"), code: Schema.Finite, message: Schema.String }),
  Schema.Struct({ kind: Schema.Literal("none") }),
]);
type Answer = typeof Answer.Type;

const HostRequest = Schema.Struct({
  op: Schema.String,
  id: Schema.optional(Schema.Int),
  kind: Schema.optional(Schema.String),
  exclude: Schema.optional(Schema.NullOr(Schema.Int)),
  after: Schema.optional(Schema.NullOr(Schema.Int)),
  before: Schema.optional(Schema.NullOr(Schema.Int)),
  most: Schema.optional(Schema.Int),
  app: Schema.optional(Schema.String),
  said: Schema.optional(Schema.String),
  text: Schema.optional(Schema.String),
  sources: Schema.optional(Schema.Array(Schema.String)),
  open: Schema.optional(Schema.NullOr(Schema.String)),
  replaces: Schema.optional(Schema.NullOr(Schema.Int)),
  vector: Schema.optional(Schema.String),
  back: Schema.optional(Schema.Boolean),
  tool: Schema.optional(Schema.String),
  ids: Schema.optional(Schema.Array(Schema.Int)),
  ms: Schema.optional(Schema.Int),
});
type HostRequest = typeof HostRequest.Type;

const Named = Schema.Struct({ name: Schema.String });

/** Most an answer from the module may take. A briefing is under a quarter of this. */
const OUT_MOST = 1 << 20;
const REQUEST_FIRST = 1 << 16;
/** `@export` and `blood_alloc` pointers are unsigned 32-bit. */
const pointer = (value: number) => value >>> 0;

const isKind = (value: unknown): value is Kind => KINDS.some((kind) => kind === value);

/** The Worker's `fact` is core's `user_fact`; the others are named alike. */
const workerKind = (value: unknown): Kind => {
  const name = value === "user_fact" ? "fact" : value;
  if (!isKind(name)) {
    throw new Error(`there is no memory kind ${JSON.stringify(value)}`);
  }
  return name;
};

const coreKind = (kind: Kind) => (kind === "fact" ? "user_fact" : kind);

function toBase64(vector: Float32Array): string {
  const bytes = new Uint8Array(vector.buffer, vector.byteOffset, vector.byteLength);
  let binary = "";
  const chunk = 32_768;
  for (let at = 0; at < bytes.length; at += chunk) {
    binary += String.fromCharCode(...bytes.subarray(at, at + chunk));
  }
  return btoa(binary);
}

function fromBase64(given: string): Float32Array {
  const binary = atob(given);
  const bytes = new Uint8Array(binary.length);
  for (let at = 0; at < binary.length; at++) {
    bytes[at] = binary.charCodeAt(at);
  }
  return new Float32Array(bytes.buffer);
}

/** A memory as core reads it: sources and open are fields of their own. */
function hostMemory(memory: Memory) {
  return {
    id: memory.id,
    kind: coreKind(memory.kind),
    text: memory.text,
    facts: "{}",
    sources: [...memory.sources],
    open: memory.open,
    superseded_by: memory.supersededBy,
    forgotten_at: memory.forgottenAt,
    occurred_at: null,
    created_at: memory.createdAt,
  };
}

/** The assistant's rules for one memory, calling the WebAssembly module. */
export class Rules {
  readonly #module: WebAssembly.Module;
  readonly #host: RuleHost;
  readonly #formatter: Intl.DateTimeFormat;
  readonly #offsets = new Map<number, number>();
  readonly #encoder = new TextEncoder();
  readonly #decoder = new TextDecoder();
  #exports: WasmExports | null = null;
  #request: number = 0;
  #requestCap: number = 0;
  #out: number = 0;
  /** A reply that did not fit, kept for the retry of the same call. */
  #pending: Uint8Array | null = null;

  constructor(module: WebAssembly.Module, host: RuleHost) {
    this.#module = module;
    this.#host = host;
    this.#formatter = new Intl.DateTimeFormat("en-US", {
      timeZone: host.timeZone,
      year: "numeric",
      month: "2-digit",
      day: "2-digit",
      hour: "2-digit",
      minute: "2-digit",
      second: "2-digit",
      hourCycle: "h23",
    });
  }

  /** For a memory probe: bytes of the module's linear memory. */
  memoryBytes(): number {
    return this.#exports?.memory.buffer.byteLength ?? 0;
  }

  /** `initialize`, `ping`, `tools/list` and the rest, as core answers them. */
  protocol(
    method: string,
    params: unknown,
    server: { readonly title: string; readonly version: string },
  ): ProtocolReply {
    const answer = this.#invoke({ op: "protocol", method, params, server });
    switch (answer.kind) {
      case "result":
        return { kind: "result", json: answer.json };
      case "error":
        return { kind: "error", code: answer.code, message: answer.message };
      default:
        return { kind: "none" };
    }
  }

  /** One tool call; with no vector, the module asks for the text to embed. */
  tools(params: unknown, app: string, assistant: string, vector?: Float32Array): ToolsReply {
    // Only context reads the user's notes; other tools don't need them.
    const notes =
      Schema.is(Named)(params) && params.name === "context" ? this.#host.store.notes() : "";
    const answer = this.#invoke({
      op: "tools",
      params,
      profile: { name: assistant, notes },
      app,
      vector: vector === undefined ? null : toBase64(vector),
    });
    switch (answer.kind) {
      case "embed":
        return { kind: "embed", text: answer.text };
      case "result":
        return {
          kind: "result",
          json: answer.json,
          refusal: "refusal" in answer ? answer.refusal : "",
        };
      case "error":
        return { kind: "error", code: answer.code, message: answer.message };
      default:
        throw new Error("the assistant module answered no tool result");
    }
  }

  /** Seconds this machine's clocks are ahead of UTC at `ms`, in the host's time zone. */
  #ahead(ms: number): number {
    const cached = this.#offsets.get(ms);
    if (cached !== undefined) {
      return cached;
    }
    const parts = this.#formatter.formatToParts(new Date(ms));
    const part = (type: string) => Number(parts.find((one) => one.type === type)?.value ?? 0);
    const local = Date.UTC(
      part("year"),
      part("month") - 1,
      part("day"),
      part("hour"),
      part("minute"),
      part("second"),
    );
    const seconds = Math.round((local - Math.floor(ms / 1000) * 1000) / 1000);
    if (this.#offsets.size > 2048) {
      this.#offsets.clear();
    }
    this.#offsets.set(ms, seconds);
    return seconds;
  }

  /** Drops the instance and its buffers; after a trap it can't be used again. */
  #discard(): void {
    this.#exports = null;
    this.#request = 0;
    this.#requestCap = 0;
    this.#out = 0;
    this.#pending = null;
  }

  /** One call to the module: its JSON request in, its JSON answer out. */
  #invoke(payload: object): Answer {
    try {
      const exports = this.#exports ?? this.#start();
      const request = this.#encoder.encode(JSON.stringify(payload));
      if (request.length > this.#requestCap) {
        if (this.#request !== 0) {
          exports.blood_free(this.#request, this.#requestCap);
          this.#request = 0;
          this.#requestCap = 0;
        }
        const cap = Math.max(REQUEST_FIRST, request.length);
        const allocated = pointer(exports.blood_alloc(cap, 16));
        if (allocated === 0) {
          throw new Error("the assistant module is out of memory");
        }
        this.#request = allocated;
        this.#requestCap = cap;
      }
      new Uint8Array(exports.memory.buffer, this.#request, request.length).set(request);
      const written = exports.clanka_call(this.#request, request.length, this.#out, OUT_MOST);
      if (written < 0) {
        throw new Error(`the assistant module needs ${-written} bytes of answer`);
      }
      const reply = this.#decoder.decode(new Uint8Array(exports.memory.buffer, this.#out, written));
      const parsed: unknown = JSON.parse(reply);
      return Schema.decodeUnknownSync(Answer)(parsed);
    } catch (error) {
      this.#discard();
      throw error;
    }
  }

  #start(): WasmExports {
    const instance = new WebAssembly.Instance(this.#module, {
      env: {
        clanka_host: (request: number, requestLen: number, out: number, outLen: number) =>
          this.#hostCall(request, requestLen, out, outLen),
        clanka_vectors: (request: number, requestLen: number, out: number, outLen: number) =>
          this.#hostVectorsCall(request, requestLen, out, outLen),
      },
    });
    const exports = instance.exports;
    const memory = exports.memory;
    const alloc = exports.blood_alloc;
    const free = exports.blood_free;
    const call = exports.clanka_call;
    const ctors = exports.__wasm_call_ctors;
    if (
      !(memory instanceof WebAssembly.Memory) ||
      typeof alloc !== "function" ||
      typeof free !== "function" ||
      typeof call !== "function"
    ) {
      throw new Error("the assistant module is missing what it exports");
    }
    // SAFETY: memory/wasm/assistant.blood exports these names with these signatures.
    const wasm: WasmExports = {
      memory,
      // SAFETY: the module's constructor function takes no arguments.
      __wasm_call_ctors: typeof ctors === "function" ? (ctors as () => void) : undefined,
      // SAFETY: memory/wasm/assistant.blood exports blood_alloc as (u32, u32) -> u32.
      blood_alloc: alloc as WasmExports["blood_alloc"],
      // SAFETY: memory/wasm/assistant.blood exports blood_free as (u32, u32) -> ().
      blood_free: free as WasmExports["blood_free"],
      // SAFETY: memory/wasm/assistant.blood exports clanka_call as (u32, u32, u32, u32) -> i32.
      clanka_call: call as WasmExports["clanka_call"],
    };
    this.#exports = wasm;
    this.#request = 0;
    this.#requestCap = 0;
    this.#pending = null;
    if (wasm.__wasm_call_ctors !== undefined) {
      wasm.__wasm_call_ctors();
    }
    const out = pointer(wasm.blood_alloc(OUT_MOST, 16));
    if (out === 0) {
      this.#exports = null;
      throw new Error("the assistant module is out of memory");
    }
    this.#out = out;
    return wasm;
  }

  /** The host import: one JSON request in, its JSON answer in `out`. */
  #hostCall(requestPtr: number, requestLen: number, outPtr: number, outLen: number): number {
    try {
      const exports = this.#exports;
      if (exports === null) {
        return 0;
      }
      let bytes: Uint8Array;
      if (this.#pending !== null) {
        bytes = this.#pending;
        this.#pending = null;
      } else {
        const request = this.#decoder.decode(
          new Uint8Array(exports.memory.buffer, requestPtr, requestLen),
        );
        bytes = this.#encoder.encode(this.#answer(request));
      }
      if (bytes.length > outLen) {
        this.#pending = bytes;
        return -bytes.length;
      }
      new Uint8Array(exports.memory.buffer, outPtr, outLen).set(bytes);
      return bytes.length;
    } catch (error) {
      // Its words could hold some of the user's, so the log gets its kind alone.
      console.error(
        JSON.stringify({
          message: "a memory host call failed",
          error: error instanceof Error ? error.name : typeof error,
        }),
      );
      return 0;
    }
  }

  /** One binary page of vectors or candidates, or `-1` when storage failed. */
  #hostVectorsCall(requestPtr: number, requestLen: number, outPtr: number, outLen: number): number {
    try {
      const exports = this.#exports;
      if (exports === null) {
        return -1;
      }
      let bytes: Uint8Array;
      if (this.#pending !== null) {
        bytes = this.#pending;
        this.#pending = null;
      } else {
        const request = this.#decoder.decode(
          new Uint8Array(exports.memory.buffer, requestPtr, requestLen),
        );
        bytes = this.#vectorBytes(request);
      }
      if (bytes.length > outLen) {
        this.#pending = bytes;
        return -bytes.length;
      }
      new Uint8Array(exports.memory.buffer, outPtr, outLen).set(bytes);
      return bytes.length;
    } catch (error) {
      // Its words could hold some of the user's, so the log gets its kind alone.
      console.error(
        JSON.stringify({
          message: "a memory vector call failed",
          error: error instanceof Error ? error.name : typeof error,
        }),
      );
      return -1;
    }
  }

  /** The binary layout the module's host_binary reads. */
  #vectorBytes(request: string): Uint8Array {
    const parsed: unknown = JSON.parse(request);
    const given = Schema.decodeUnknownSync(HostRequest)(parsed);
    const { store } = this.#host;
    const after = given.after ?? null;
    const most = given.most ?? 0;
    if (given.op === "vectors") {
      const rows = store.vectors(after, most);
      const bytes = new Uint8Array(
        4 + rows.reduce((sum, one) => sum + 12 + one.vector.byteLength, 0),
      );
      const view = new DataView(bytes.buffer);
      view.setUint32(0, rows.length, true);
      let at = 4;
      for (const row of rows) {
        view.setBigInt64(at, BigInt(row.id), true);
        at += 8;
        view.setUint32(at, row.vector.length, true);
        at += 4;
        bytes.set(
          new Uint8Array(row.vector.buffer, row.vector.byteOffset, row.vector.byteLength),
          at,
        );
        at += row.vector.byteLength;
      }
      return bytes;
    }
    if (given.op === "candidates") {
      const rows = store
        .candidates(workerKind(given.kind), given.exclude ?? null, after, most)
        .map((row) => ({ ...row, textBytes: this.#encoder.encode(row.text) }));
      const bytes = new Uint8Array(
        4 + rows.reduce((sum, one) => sum + 16 + one.vector.byteLength + one.textBytes.length, 0),
      );
      const view = new DataView(bytes.buffer);
      view.setUint32(0, rows.length, true);
      let at = 4;
      for (const row of rows) {
        view.setBigInt64(at, BigInt(row.id), true);
        at += 8;
        view.setUint32(at, row.vector.length, true);
        at += 4;
        bytes.set(
          new Uint8Array(row.vector.buffer, row.vector.byteOffset, row.vector.byteLength),
          at,
        );
        at += row.vector.byteLength;
        view.setUint32(at, row.textBytes.length, true);
        at += 4;
        bytes.set(row.textBytes, at);
        at += row.textBytes.length;
      }
      return bytes;
    }
    throw new Error("there is no such vector call");
  }

  /** The storage and clock side of one host request; it never throws into the module. */
  #answer(request: string): string {
    try {
      const parsed: unknown = JSON.parse(request);
      const given = Schema.decodeUnknownSync(HostRequest)(parsed);
      return JSON.stringify(this.#dispatch(given));
    } catch (error) {
      if (error instanceof Refused) {
        return JSON.stringify({ error: { message: error.message, kind: "invalid" } });
      }
      // Its words could hold some of the user's, so the log gets its kind alone.
      console.error(
        JSON.stringify({
          message: "a memory storage call failed",
          error: error instanceof Error ? error.name : typeof error,
        }),
      );
      return JSON.stringify({ error: { message: "the memory's side failed", kind: "failed" } });
    }
  }

  #dispatch(given: HostRequest): object {
    const { store } = this.#host;
    switch (given.op) {
      case "all":
        return { memories: store.memories().map(hostMemory), error: null };
      case "active":
        return {
          memories: store.active(given.before ?? null, given.most ?? 0).map(hostMemory),
          error: null,
        };
      case "active_briefs":
        return {
          briefs: store
            .activeBriefs(given.before ?? null, given.most ?? 0)
            .map((one) => ({ id: one.id, kind: coreKind(one.kind), open: one.open })),
          error: null,
        };
      case "memory": {
        const id = given.id ?? 0;
        try {
          return { memory: hostMemory(store.memory(id)), error: null };
        } catch (error) {
          if (error instanceof Refused) {
            return { memory: null, error: { message: error.message, kind: "not_found" } };
          }
          throw error;
        }
      }
      case "keep": {
        if (given.vector === undefined) {
          throw new Error("a memory was kept without a vector");
        }
        const id = store.keep(
          given.app ?? "",
          given.said ?? "",
          workerKind(given.kind),
          given.text ?? "",
          given.sources ?? [],
          given.open ?? null,
          given.replaces ?? null,
          fromBase64(given.vector),
        );
        return { id, error: null };
      }
      case "forget":
        store.forget(given.id ?? 0, given.back === true);
        return { error: null };
      case "read":
        store.read(given.app ?? "", given.tool ?? "", given.ids ?? []);
        return { error: null };
      case "said":
        return { said: store.said(given.id ?? 0), error: null };
      case "now":
        return { ms: this.#host.now(), error: null };
      case "ahead":
        return { seconds: this.#ahead(given.ms ?? 0), error: null };
      default:
        return { error: { message: "there is no such storage call", kind: "failed" } };
    }
  }
}
