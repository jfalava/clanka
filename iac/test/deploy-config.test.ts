import { mkdtempSync, rmSync, writeFileSync } from "node:fs";
import { tmpdir } from "node:os";
import { join } from "node:path";

import { afterEach, expect, test } from "vitest";

import { loadDeployConfig } from "../src/deploy-config";

const made: Array<string> = [];

afterEach(() => {
  for (const dir of made.splice(0)) {
    rmSync(dir, { recursive: true });
  }
});

/** A directory to run from, holding these files. */
const directory = (files: Record<string, string> = {}) => {
  const dir = mkdtempSync(join(tmpdir(), "clanka-deploy-"));
  made.push(dir);
  for (const [name, content] of Object.entries(files)) {
    writeFileSync(join(dir, name), content);
  }
  return dir;
};

test("with no config a clone deploys on its workers.dev URL, without the console", () => {
  expect(loadDeployConfig({}, directory())).toEqual({
    name: "clanka",
    domain: undefined,
    access: undefined,
    memory: undefined,
    source: undefined,
  });
});

test("clanka.deploy.json is found where Alchemy runs; CLANKA_DEPLOY_CONFIG wins over it", () => {
  const dir = directory({
    "clanka.deploy.json": JSON.stringify({ domain: "clanka.example.com" }),
    "other.json": JSON.stringify({
      name: "clanka-staging",
    }),
  });
  expect(loadDeployConfig({}, dir)).toMatchObject({ domain: "clanka.example.com" });
  expect(loadDeployConfig({ CLANKA_DEPLOY_CONFIG: "./other.json" }, dir)).toEqual({
    name: "clanka-staging",
    domain: undefined,
    access: undefined,
    memory: undefined,
    source: join(dir, "other.json"),
  });
});

test("CLANKA_DEPLOY_CONFIG can hold the config itself, as Workers Builds sets it", () => {
  const dir = directory({ "clanka.deploy.json": JSON.stringify({ domain: "clanka.example.com" }) });
  const json = JSON.stringify({
    domain: "clanka.jfa.example",
  });
  expect(loadDeployConfig({ CLANKA_DEPLOY_CONFIG: ` ${json}\n` }, dir)).toEqual({
    name: "clanka",
    domain: "clanka.jfa.example",
    access: undefined,
    memory: undefined,
    source: "CLANKA_DEPLOY_CONFIG",
  });
  for (const bad of ['{"domian": "clanka.example.com"}', "{"]) {
    expect(() => loadDeployConfig({ CLANKA_DEPLOY_CONFIG: bad }, dir)).toThrow(
      "CLANKA_DEPLOY_CONFIG is not a deploy config",
    );
  }
});

test("an Access application brings the console, and the docs key of 0.15 still deploys", () => {
  const access = { teamDomain: "team.cloudflareaccess.com", aud: "0".repeat(64) };
  const json = JSON.stringify({
    domain: "clanka.jfa.example",
    docs: true,
    access,
  });
  expect(loadDeployConfig({ CLANKA_DEPLOY_CONFIG: json }, directory())).toEqual({
    name: "clanka",
    domain: "clanka.jfa.example",
    access,
    memory: undefined,
    source: "CLANKA_DEPLOY_CONFIG",
  });
});

test("a named file that is missing, a typo or a malformed value is an error, not a default", () => {
  const dir = directory({
    "typo.json": JSON.stringify({ domian: "clanka.example.com" }),
    "name.json": JSON.stringify({ name: "Clanka Staging" }),
    "team.json": JSON.stringify({
      access: { teamDomain: "https://team.cloudflareaccess.com", aud: "0".repeat(64) },
    }),
    "zone.json": JSON.stringify({ memory: { timeZone: "Europe/Valencia" } }),
    "broken.json": "{",
  });
  expect(
    loadDeployConfig({ CLANKA_DEPLOY_CONFIG: '{"memory":{"timeZone":"Europe/Madrid"}}' }, dir),
  ).toMatchObject({ memory: { timeZone: "Europe/Madrid" } });
  for (const name of [
    "zone.json",
    "missing.json",
    "typo.json",
    "name.json",
    "team.json",
    "broken.json",
  ]) {
    expect(() => loadDeployConfig({ CLANKA_DEPLOY_CONFIG: name }, dir)).toThrow(name);
  }
});
