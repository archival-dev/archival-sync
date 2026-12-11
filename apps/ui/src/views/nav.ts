import { t } from "../copy";
import { shortHash, time } from "../format";
import { View } from "./view";

export class Nav extends View {
  static get id() {
    return "nav";
  }

  get id() {
    return Nav.id;
  }

  showing() {
    return this.connected;
  }

  mount() {
    return [
      this.eventListener("nav-refresh", "click", () => this.dispatchEvent("Refresh")),
      this.eventListener("nav-sync", "click", () => this.dispatchEvent("SyncNow")),
      this.eventListener("nav-disconnect", "click", () => this.dispatchEvent("Disconnect")),
    ];
  }

  updated() {
    const { route, network, loading, working } = this.state;
    const { folder } = this.state;
    this.setHidden("nav-disconnect", !!folder);
    this.setHidden("nav-sync", !folder);
    this.setHidden("nav-settings", !folder);
    const synced = this.el("nav-synced");
    this.setHidden(synced, !folder || (!folder.synced.error && folder.synced.atMs === null));
    if (folder) {
      const { error, atMs, removed } = folder.synced;
      synced.classList.toggle("failed", !!error);
      synced.textContent = removed
        ? t("nav.removed")
        : error
          ? t("nav.sync-failed")
          : t("nav.synced", { time: time(atMs ?? 0) });
      synced.title = error ?? "";
    }
    this.el("nav-network").textContent = this.state.name ?? "";
    for (const link of this.rootElement?.querySelectorAll<HTMLElement>("[data-screen]") ?? []) {
      if (link.dataset["screen"] === route.screen) {
        link.setAttribute("aria-current", "page");
      } else {
        link.removeAttribute("aria-current");
      }
    }
    this.el("nav-main").textContent = network?.main ? shortHash(network.main) : "";
    this.rootElement?.setAttribute("aria-busy", String(loading));
    const progress = this.el<HTMLProgressElement>("nav-progress");
    progress.classList.toggle("hidden", !working);
    if (working?.progress == null) {
      progress.removeAttribute("value");
    } else {
      progress.value = working.progress;
    }
  }
}
