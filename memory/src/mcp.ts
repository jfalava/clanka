// The assistant as a Model Context Protocol server: one JSON-RPC message in,
// its answer out. It keeps no session, so any request may reach it first. The
// rules, tool texts and replies are core/assistant.blood, compiled to
// WebAssembly (rules.ts); this side is the JSON-RPC envelope and the embedding.
import { Schema } from "effect";

import type { ProtocolReply, Rules } from "./rules";

const Request = Schema.Struct({
  jsonrpc: Schema.Literal("2.0"),
  id: Schema.optional(Schema.Union([Schema.String, Schema.Finite])),
  method: Schema.String,
  params: Schema.optional(Schema.Record(Schema.String, Schema.Unknown)),
});

/** Who is asking: an app, and the user's assistant its token opens, by its alias. */
export interface Caller {
  readonly app: string;
  readonly assistant: string;
}

/** One vector for each text, in order. */
export type Embed = (texts: readonly string[]) => Promise<Float32Array[]>;

/** The server this Worker names itself as. */
const SERVER = { title: "clanka memory", version: "1" } as const;

async function vectorOf(embed: Embed, text: string): Promise<Float32Array> {
  const [vector] = await embed([text]);
  if (vector === undefined) {
    throw new Error("a text came back without a vector");
  }
  return vector;
}

const PARSE_ERROR = -32_700;
const INVALID_REQUEST = -32_600;
const METHOD_NOT_FOUND = -32_601;
const INVALID_PARAMS = -32_602;
const INTERNAL_ERROR = -32_603;
/** Tool names that may go in the log; anything else could be the user's words. */
const KNOWN_TOOLS = new Set(["context", "recall", "remember", "forget"]);

const failure = (id: string | number | null, code: number, message: string) => ({
  jsonrpc: "2.0",
  id,
  error: { code, message },
});

/** The answer to one message from `caller`; none to a notification. */
export async function hear(
  rules: Rules,
  embed: Embed,
  caller: Caller,
  body: string,
): Promise<object | null> {
  let message: unknown;
  try {
    message = JSON.parse(body);
  } catch {
    return failure(null, PARSE_ERROR, "that is not JSON");
  }
  if (!Schema.is(Request)(message)) {
    return failure(null, INVALID_REQUEST, "that is not one JSON-RPC 2.0 message");
  }
  const { id, method, params } = message;
  if (id === undefined) {
    return null;
  }
  const answer = (result: object) => ({ jsonrpc: "2.0", id, result });
  if (method === "tools/call") {
    const given = params ?? {};
    const named = typeof given.name === "string" ? given.name : "";
    const tool = KNOWN_TOOLS.has(named) ? named : "unknown";
    try {
      let reply = rules.tools(given, caller.app, caller.assistant);
      if (reply.kind === "embed") {
        const vector = await vectorOf(embed, reply.text);
        reply = rules.tools(given, caller.app, caller.assistant, vector);
      }
      if (reply.kind === "embed") {
        return failure(id, INVALID_PARAMS, "the tool asked for a vector twice");
      }
      if (reply.kind === "error") {
        return failure(id, reply.code, reply.message);
      }
      if (reply.refusal !== "" && reply.refusal !== "invalid" && reply.refusal !== "not_found") {
        // Its words could hold some of the user's, so the log gets its kind alone.
        console.error(JSON.stringify({ message: "a tool failed", tool, error: reply.refusal }));
      }
      // SAFETY: core/assistant.blood encodes every tool result as one JSON object.
      return answer(JSON.parse(reply.json) as object);
    } catch (error) {
      // Its words could hold some of the user's, so the log gets its kind alone.
      console.error(
        JSON.stringify({
          message: "a tool failed",
          tool,
          error: error instanceof Error ? error.name : typeof error,
        }),
      );
      return answer({
        content: [{ type: "text", text: `${tool} failed on the memory's side; try again later` }],
        isError: true,
      });
    }
  }
  let reply: ProtocolReply;
  try {
    reply = rules.protocol(method, params ?? {}, SERVER);
  } catch (error) {
    console.error(
      JSON.stringify({
        message: "a protocol call failed",
        error: error instanceof Error ? error.name : typeof error,
      }),
    );
    return failure(id, INTERNAL_ERROR, "the memory's side failed");
  }
  if (reply.kind === "error") {
    return failure(id, reply.code, reply.message);
  }
  if (reply.kind === "none") {
    return failure(id, METHOD_NOT_FOUND, `no method ${JSON.stringify(method)}`);
  }
  // SAFETY: core/assistant.blood encodes every protocol result as one JSON object.
  return answer(JSON.parse(reply.json) as object);
}
