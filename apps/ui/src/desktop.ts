import { start } from "./app";
import type { Event, State } from "./brain";

interface Tauri {
  core: { invoke<T>(command: string, args?: Record<string, unknown>): Promise<T> };
  event: { listen<T>(event: string, handler: (event: { payload: T }) => void): Promise<() => void> };
}

declare global {
  interface Window {
    __TAURI__: Tauri;
  }
}

void start(async (render, route) => {
  const { core, event } = window.__TAURI__;
  const send = (sent: Event) => void core.invoke("send", { event: sent }).catch(console.error);
  await event.listen<State>("state", ({ payload }) => render(payload));
  render(await core.invoke<State>("state"));
  send({ Navigate: route });
  return { send };
});
