/**
 * Take every screenshot of the App pages (public/app/) from the app's fixtures,
 * headless, in both themes: `<name>.png` dark and `<name>-light.png` light.
 * The pages show the one that matches the site's theme (src/components/ThemedImage.astro).
 *
 *   cargo build -p clanka-app && bun scripts/app-screenshots.ts
 *
 * Retake them when the UI changes, and home.png after a version bump: it shows the version.
 */
import { execFileSync } from "node:child_process";
import { existsSync } from "node:fs";
import { join, resolve } from "node:path";

const root = resolve(import.meta.dirname, "../..");
const app = join(root, "target/debug/clanka-app");
const out = join(root, "docs/public/app");

interface Shot {
  /** The file, without `.png`; also the scene unless `scene` says otherwise. */
  name: string;
  scene?: string;
  size?: string;
  window?: string;
  crop?: string;
  /** Pixels to keep after the snap: width, height, then the offset from the top left. */
  cut?: [number, number, number, number];
}

const SHOTS: Shot[] = [
  { name: "add-menu" },
  { name: "check-recall", scene: "toolbox-eval", size: "1100x1180" },
  { name: "delete" },
  { name: "doctor", scene: "doctor-on" },
  { name: "draft" },
  { name: "exported" },
  { name: "home", scene: "home-chores" },
  { name: "imported" },
  { name: "log" },
  { name: "lore", scene: "lore-entry" },
  { name: "lore-tab", scene: "lore-notes" },
  { name: "memories" },
  { name: "move", scene: "move-ask" },
  { name: "moved" },
  { name: "new-companion" },
  { name: "overview" },
  { name: "rebuild", scene: "rebuild-doctor" },
  { name: "recall" },
  { name: "restore", scene: "restore-ask" },
  { name: "settings-general", size: "640x830", window: "settings" },
  { name: "settings-licenses", size: "640x580", window: "settings" },
  {
    name: "settings-machines",
    scene: "settings-machine-open",
    size: "640x580",
    window: "settings",
  },
  { name: "snapshots", size: "1100x1560", crop: "snapshots" },
  { name: "soul", scene: "soul-changed" },
  { name: "tidy" },
  { name: "tidy-ask" },
  { name: "toolbox" },
  // The banner in the bottom right corner.
  { name: "update-banner", scene: "update-available", cut: [900, 200, 1300, 1240] },
];

if (!existsSync(app)) {
  throw new Error(`No ${app}: run \`cargo build -p clanka-app\` first.`);
}
for (const shot of SHOTS) {
  for (const theme of ["dark", "light"]) {
    const file = join(out, `${shot.name}${theme === "light" ? "-light" : ""}.png`);
    const args = ["--snap", file, "--scene", shot.scene ?? shot.name];
    args.push("--size", shot.size ?? "1100x720", "--theme", theme);
    if (shot.window) {
      args.push("--window", shot.window);
    }
    if (shot.crop) {
      args.push("--crop", shot.crop);
    }
    execFileSync(app, args, { stdio: "ignore" });
    if (shot.cut) {
      const [width, height, x, y] = shot.cut;
      const cut = ["-c", `${height}`, `${width}`, "--cropOffset", `${y}`, `${x}`, file];
      execFileSync("sips", cut, { stdio: "ignore" });
    }
    console.info(file.slice(root.length + 1));
  }
}
