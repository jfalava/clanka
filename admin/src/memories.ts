import { Schema } from "effect";

import { KINDS } from "./api";
import type { Memory } from "./api";

/** What an assistant's page shows of its memories. */

export const Standing = Schema.Literals(["current", "replaced", "forgotten"]);
export type Standing = typeof Standing.Type;

/** An empty string asks for every one. */
export const MemoryFilters = Schema.Struct({
  standing: Schema.Union([Standing, Schema.Literal("")]),
  kind: Schema.Union([Schema.Literals(KINDS), Schema.Literal("")]),
  app: Schema.String,
  text: Schema.String,
});
export type MemoryFilters = typeof MemoryFilters.Type;

export const standing = (memory: Memory): Standing => {
  if (memory.supersededBy !== null) {
    return "replaced";
  } else if (memory.forgottenAt !== null) {
    return "forgotten";
  } else {
    return "current";
  }
};

/** Without case or accents, so "camion" finds "camión". */
const plain = (text: string) => text.normalize("NFD").replaceAll(/\p{M}/gu, "").toLowerCase();

/** The memories the filters ask for, newest first. */
export const matching = (
  memories: ReadonlyArray<Memory>,
  filters: MemoryFilters,
): ReadonlyArray<Memory> => {
  const words = plain(filters.text).split(/\s+/u);
  return memories
    .filter((memory) => {
      const text = plain(
        [`#${memory.id}`, memory.text, memory.said, memory.open ?? "", ...memory.sources].join(" "),
      );
      return (
        (filters.standing === "" || filters.standing === standing(memory)) &&
        (filters.kind === "" || filters.kind === memory.kind) &&
        (filters.app === "" || filters.app === memory.app) &&
        words.every((word) => text.includes(word))
      );
    })
    .toReversed();
};

/** What deleting a memory does to the ones it had replaced. */
export const removal = (memory: Memory, memories: ReadonlyArray<Memory>): string => {
  const older = memories.filter(({ supersededBy }) => supersededBy === memory.id);
  const gone = `No app sees #${memory.id} again, and this can't be undone here. The daily copies hold it for up to 90 days more.`;
  if (older.length === 0 || standing(memory) !== "current") {
    return gone;
  }
  return `${older.map(({ id, text }) => `This makes #${id}, which it replaced, current again: “${text}”`).join(" ")} Delete that one too if you want neither. ${gone}`;
};
