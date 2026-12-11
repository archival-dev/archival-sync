import { t } from "../copy";
import { bytes, shortHash } from "../format";
import { href, View } from "./view";

export class Browser extends View {
  static get id() {
    return "browser";
  }

  get id() {
    return Browser.id;
  }

  showing() {
    return this.connected && this.state.route.screen === "browser";
  }

  mount() {
    return [
      this.eventListener(
        "browser-entries",
        "click",
        (_, button) => {
          const { path, size } = (button.closest(".entry") as HTMLElement).dataset;
          const commit = this.state.listing?.commit;
          if (path && size && commit) {
            this.dispatchEvent({ Download: { path, size: Number(size), at: { Commit: commit } } });
          }
        },
        ".entry-download",
      ),
    ];
  }

  updated() {
    const route = this.state.route;
    if (route.screen !== "browser") {
      return;
    }
    const { commit, path } = route;
    this.setContent(
      "browser-crumbs",
      this.crumbs(path, t("browser.root"), (folder) => href({ screen: "browser", commit, path: folder })),
    );
    this.setHidden("browser-at-main", commit !== null);
    this.setHidden("browser-at-commit", commit === null);
    this.setHidden("browser-back", commit === null);
    if (commit !== null) {
      this.el("browser-at-commit").textContent = t("browser.at-commit", { commit: shortHash(commit) });
    }
    this.el<HTMLAnchorElement>("browser-back").href = href({ screen: "browser", commit: null, path });
    this.el<HTMLAnchorElement>("browser-history").href = href({ screen: "graph", path, node: null });

    const listing = this.state.listing;
    const entries = listing?.path === path ? listing.entries : [];
    this.setHidden("browser-empty", !listing || entries.length > 0);
    this.setContent(
      "browser-entries",
      entries.map((entry) => {
        const el = this.template("entry");
        const folder = entry.size === null;
        el.classList.toggle("entry-folder", folder);
        this.setData(el, { path: entry.path, size: String(entry.size ?? "") });
        const name = this.findElement(el, ".entry-name") as HTMLAnchorElement;
        name.textContent = entry.name;
        name.href = folder
          ? href({ screen: "browser", commit, path: entry.path })
          : href({ screen: "graph", path: entry.path, node: null });
        this.setContent(el, folder ? "" : bytes(entry.size ?? 0), ".entry-size");
        this.setHidden(el, folder, ".entry-download");
        return el;
      }),
    );
  }
}
