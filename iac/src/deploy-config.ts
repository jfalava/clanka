// What a deployment of this stack is: the names of its Workers and database,
// its hostname, the Cloudflare Access application in front of the telemetry
// console, and whether it has the assistant's memory. Everything lives in the deploying account, so a clone in another
// account deploys its own copy; a second deployment in the same account needs a
// `name` of its own, or it takes over the first one's Workers
// and database.
//
// CLANKA_DEPLOY_CONFIG holds the config itself (JSON, starting with `{`) or
// names its file; unset, the file is clanka.deploy.json in the directory
// Alchemy runs from (iac/, gitignored), else there is none: the site on the
// router's workers.dev URL. This repository's own deployment is not in it: the
// package scripts take it from
// CLANKA_DEPLOY_CONFIG, which Workers Builds sets, else from the gitignored
// clanka.production.deploy.json.
import { existsSync, readFileSync } from "node:fs";
import { resolve } from "node:path";

import { Schema } from "effect";

const Access = Schema.Struct({
  /** The Access team's domain, `<team>.cloudflareaccess.com`. */
  teamDomain: Schema.String.check(Schema.isPattern(/^[a-z0-9-]+\.cloudflareaccess\.com$/)),
  /** The audience tag of the Access application on `<domain>/admin`. */
  aud: Schema.String.check(Schema.isPattern(/^[0-9a-f]{64}$/)),
});

const isTimeZone = (name: string) => {
  try {
    return new Intl.DateTimeFormat("en", { timeZone: name }).resolvedOptions().timeZone !== "";
  } catch {
    return false;
  }
};

const Memory = Schema.Struct({
  /** Whose midnight a day ends at, as "Europe/Madrid". */
  timeZone: Schema.String.check(
    Schema.makeFilter((name) => isTimeZone(name) || "it is no IANA time zone"),
  ),
  /**
   * "eu" keeps the database in the EU. Another value is another, empty database: set it before
   * the first deploy and leave it.
   */
  jurisdiction: Schema.optional(Schema.Literal("eu")),
});

const DeployFile = Schema.Struct({
  /** What every Worker and the database are named after: `<name>-router` and so on. */
  name: Schema.optional(Schema.String.check(Schema.isPattern(/^[a-z][a-z0-9-]{0,30}$/))),
  /** The router's hostname, in a zone of the account. None: its workers.dev URL. */
  domain: Schema.optional(Schema.String.check(Schema.isMinLength(1))),
  /**
   * Read by the stack `stable` had up to 0.15, and by nothing here. Workers Builds has one
   * CLANKA_DEPLOY_CONFIG for whatever commit it builds, so the value that stack needs must not
   * fail this one. It goes once the variable no longer sets it.
   */
  docs: Schema.optional(Schema.Unknown),
  /** Deploy the telemetry console at /admin, behind this Access application. */
  access: Schema.optional(Access),
  /** Deploy the assistant's memory at /memory/mcp. */
  memory: Schema.optional(Memory),
});

export interface DeployConfig {
  readonly name: string;
  readonly domain: string | undefined;
  readonly access: typeof Access.Type | undefined;
  readonly memory: typeof Memory.Type | undefined;
  /** The file read, `CLANKA_DEPLOY_CONFIG` when the variable held the config, or undefined when there was none. */
  readonly source: string | undefined;
}

const DEFAULT_NAME = "clanka";

const decode = Schema.decodeUnknownSync(DeployFile, { onExcessProperty: "error" });

export function loadDeployConfig(
  env: Record<string, string | undefined> = process.env,
  cwd: string = process.cwd(),
): DeployConfig {
  const chosen = env.CLANKA_DEPLOY_CONFIG?.trim();
  if (chosen?.startsWith("{")) {
    return fromJson(chosen, "CLANKA_DEPLOY_CONFIG");
  }
  const local = resolve(cwd, "clanka.deploy.json");
  const path = chosen ? resolve(cwd, chosen) : existsSync(local) ? local : undefined;
  if (path === undefined) {
    return {
      name: DEFAULT_NAME,
      domain: undefined,
      access: undefined,
      memory: undefined,
      source: undefined,
    };
  }
  if (!existsSync(path)) {
    throw new Error(`CLANKA_DEPLOY_CONFIG names ${path}, which does not exist.`);
  }
  return fromJson(readFileSync(path, "utf8"), path);
}

function fromJson(json: string, source: string): DeployConfig {
  let file: typeof DeployFile.Type;
  try {
    file = decode(JSON.parse(json));
  } catch (error) {
    throw new Error(`${source} is not a deploy config: ${String(error)}`, { cause: error });
  }
  return {
    name: file.name ?? DEFAULT_NAME,
    domain: file.domain,
    access: file.access,
    memory: file.memory,
    source,
  };
}
