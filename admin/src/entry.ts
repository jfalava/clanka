import "./styles.css";
import "@jfalava/ui-brand/signature.css";
import "@jfalava/ui-brand/signature";
import { readRailCollapsed, readThemeMode } from "@jfalava/ui-effect-ui/preferences";
import { Effect, Layer } from "effect";
import { Router } from "effect/ui";
import { BrowserHost, BrowserRouter } from "effect/ui/html";

import { App } from "./App";
import { HubRoute } from "./routes";

const root = document.getElementById("root");
if (root === null) {
  throw new Error("index.html has no #root element");
}

// A deploy replaces the hashed files, so a page from before it may ask for one that is gone.
window.addEventListener("vite:preloadError", () => location.reload());

const chrome = { theme: readThemeMode(), isRailCollapsed: readRailCollapsed() };

Layer.suspend(() =>
  BrowserHost.mount(
    App,
    Router.props(HubRoute).pipe(Effect.map(({ route }) => ({ route, ...chrome }))),
    root,
  ),
).pipe(Layer.provide(BrowserRouter.layer({ routes: HubRoute })), Layer.launch, Effect.runFork);
