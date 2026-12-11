import { t } from "../copy";
import { href, View } from "./view";

/** Revisions made in the folder shown that someone else's change replaced. */
export class Replaced extends View {
  static get id() {
    return "replaced";
  }

  get id() {
    return Replaced.id;
  }

  showing() {
    return this.connected && !!this.state.folder?.replaced.length;
  }

  mount() {
    return [
      this.eventListener("replaced-list", "click", (event) => {
        const target = event.target as HTMLElement;
        const path = target.closest<HTMLElement>("[data-path]")?.dataset["path"];
        if (path !== undefined && target.closest(".replaced-dismiss")) {
          this.dispatchEvent({ DismissReplaced: { path } });
        }
      }),
    ];
  }

  updated() {
    this.setContent(
      "replaced-list",
      (this.state.folder?.replaced ?? []).map(({ path, rev, user, kind }) => {
        const el = this.template("replaced-item");
        this.setData(el, { path });
        const how = kind === "reset" || kind === "promote" ? kind : "edit";
        this.setContent(el, t(`replaced.${how}`, { user, path }), ".replaced-text");
        const open = this.findElement(el, ".replaced-open") as HTMLAnchorElement;
        open.href = href({ screen: "graph", path, node: rev });
        return el;
      }),
    );
  }
}
