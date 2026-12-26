import "./styles.css";
import { Effect } from "effect";
import { Runtime } from "foldkit";

import * as Telemetry from "./main";
import * as Memory from "./memory";
import { view as memoryView } from "./memory-view";
import { Theme, applyTheme, savedTheme } from "./theme";
import { view as telemetryView } from "./view";

const theme = savedTheme();
applyTheme(theme);

const container = document.getElementById("root");
const flags = { flags: Effect.succeed(theme) };

// Two applications, one for each page; the links between them load the page again.
if (/^\/admin\/memory\/?$/.test(location.pathname)) {
  const { Model, Message, init, update } = Memory;
  Runtime.run(
    Runtime.makeApplication({
      Model,
      Flags: Theme,
      init,
      update,
      view: memoryView,
      container,
      devTools: { Message },
    }),
    flags,
  );
} else {
  const { Model, Message, init, update } = Telemetry;
  Runtime.run(
    Runtime.makeApplication({
      Model,
      Flags: Theme,
      init,
      update,
      view: telemetryView,
      container,
      devTools: { Message },
    }),
    flags,
  );
}
