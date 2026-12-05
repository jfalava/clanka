import { existsSync } from "node:fs";
import { join } from "node:path";
import type { HastPluginDefinition } from "@cloudflare/nimbus-docs/markdown";

/**
 * An app screenshot (`/app/<name>.png`, dark) with a light twin beside it
 * (`/app/<name>-light.png`, from scripts/app-screenshots.ts) becomes both images, and the
 * site's theme, the toggle's or the system's, shows one (BaseLayout's `.themed-*` rule).
 * The Markdown version of the page keeps the one image.
 */
export function themedScreenshots(): HastPluginDefinition {
  // Astro builds from docs/, where public/ is.
  const publicDir = join(process.cwd(), "public");
  return {
    name: "clanka:themed-screenshots",
    element: {
      filter: ["img"],
      visit(node, ctx) {
        const src = node.properties?.src;
        if (
          typeof src !== "string" ||
          !src.startsWith("/app/") ||
          !src.endsWith(".png")
        ) {
          return;
        }
        // Each image this inserts has its class, so it is not taken again.
        if (node.properties?.className) {
          return;
        }
        const light = src.replace(/\.png$/, "-light.png");
        if (!existsSync(join(publicDir, light))) {
          return;
        }
        const img = (source: string, className: string) => ({
          type: "element" as const,
          tagName: "img",
          properties: {
            ...node.properties,
            src: source,
            className: [className],
          },
          children: [],
        });
        ctx.insertBefore(node, img(light, "themed-light"));
        ctx.insertBefore(node, img(src, "themed-dark"));
        ctx.removeNode(node);
      },
    },
  };
}
