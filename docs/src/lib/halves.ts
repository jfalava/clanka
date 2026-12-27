/**
 * The docs' top-level sidebar groups: clanka's two halves and what they share. The sidebar shows
 * one at a time and `DocsSwitcher.astro` swaps them. `label` is the group's in `astro.config.ts`.
 */
export const halves = [
  {
    id: "assistants",
    label: "Assistants",
    tagline: "One memory for your apps",
    docs: "/assistant/",
    landing: "/for/assistants/",
  },
  {
    id: "role-playing",
    label: "Role playing",
    tagline: "Characters who remember",
    docs: "/getting-started/",
    landing: "/for/role-playing/",
  },
  {
    id: "reference",
    label: "Reference",
    tagline: "Commands, settings, the app",
    docs: "/install/",
    landing: undefined,
  },
] as const;

export type Half = (typeof halves)[number];
