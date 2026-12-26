// The door: an assistant's address, one method, and only with the token of an app let in to it.

/** Longest message an app may send. */
const BODY_MOST = 65_536;
/** An assistant's id or its alias. */
const ADDRESS = /^\/([a-z0-9-]{1,40})\/?$/;
const TOKEN = /^clanka_[0-9a-f]{64}$/;

/** What a message gets: 401 when its token opens no assistant at that address, 202 for a notification. */
export type Answer =
  | { readonly status: 200; readonly body: string }
  | { readonly status: 202 | 401; readonly body: null };

const refuse = (status: number, error: string, headers?: HeadersInit) =>
  Response.json({ error }, { status, headers });

const unknown = () =>
  refuse(401, "send the app's token as Authorization: Bearer <token>", {
    "WWW-Authenticate": "Bearer",
  });

export async function serve(
  request: Request,
  ask: (token: string, key: string, body: string) => Promise<Answer>,
): Promise<Response> {
  const key = ADDRESS.exec(new URL(request.url).pathname)?.[1];
  if (key === undefined) {
    return refuse(404, "an assistant is at its id or its alias");
  }
  const token = /^Bearer (\S+)$/i.exec(request.headers.get("Authorization") ?? "")?.[1];
  // What can't be a token never wakes the database.
  if (token === undefined || !TOKEN.test(token)) {
    return unknown();
  }
  if (request.method !== "POST") {
    return refuse(405, "POST only", { Allow: "POST" });
  }
  const tooLong = () => refuse(413, `a message holds at most ${BODY_MOST} bytes`);
  if (Number(request.headers.get("Content-Length") ?? 0) > BODY_MOST) {
    return tooLong();
  }
  const body = await request.text();
  if (body.length > BODY_MOST) {
    return tooLong();
  }
  const answer = await ask(token, key, body);
  if (answer.status === 401) {
    return unknown();
  }
  return new Response(answer.body, {
    status: answer.status,
    headers: answer.body === null ? {} : { "Content-Type": "application/json" },
  });
}
