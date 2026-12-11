import { cre8, type Upd8ViewConstructor } from "upd8";
import type { Event, Route, State } from "./brain";
import { copier, en, t } from "./copy";
import { href, parseRoute } from "./routes";
import { Activity } from "./views/activity";
import { Browser } from "./views/browser";
import { Confirm } from "./views/confirm";
import { GraphView } from "./views/graph";
import { Nav } from "./views/nav";
import { Notice } from "./views/notice";
import { Replaced } from "./views/replaced";
import { Revision } from "./views/revision";
import { Settings } from "./views/settings";
import { Setup } from "./views/setup";

const POLL_MS = 15_000;

/** The app, wherever it runs: it is sent what the person does and answers with states to draw. */
export interface Brain {
  send(event: Event): void;
}

/** Starts a brain on the screen `route`; it hands each state to `render`. */
export type Boot = (render: (state: State) => void, route: Route) => Promise<Brain>;

/** What a page adds for the screens it supplies markup for. */
export interface Extras {
  views?: Upd8ViewConstructor<State, Event>[];
  copy?: Record<string, string>;
}

/** Draws the brain's states in this page and sends it what the person does. */
export async function start(boot: Boot, extras: Extras = {}): Promise<Brain> {
  copier({ ...en, ...extras.copy }).applyCopy(document);
  document.title = t("app.title");

  const views = [Nav, Notice, Replaced, Confirm, Setup, Settings, Activity, Browser, GraphView, Revision, ...(extras.views ?? [])];
  let brain: Brain | undefined;
  let draw: ((state: State) => unknown) | undefined;
  const render = (state: State) => {
    draw ??= cre8<State, Event>(views)(state, (event) => brain?.send(event));
    if (state.folder && href(state.route) !== location.hash) {
      history.replaceState(null, "", href(state.route));
    }
    void draw(state);
  };
  const started = (brain = await boot(render, parseRoute(location.hash)));

  window.addEventListener("hashchange", () => started.send({ Navigate: parseRoute(location.hash) }));
  setInterval(() => {
    if (document.visibilityState === "visible") {
      started.send("Refresh");
    }
  }, POLL_MS);
  return started;
}
