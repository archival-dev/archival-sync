import { Upd8View } from "upd8";
import type { Event, State } from "../brain";
import { href } from "../routes";

export class View extends Upd8View<State, Event> {
  protected setHidden(el: string | HTMLElement, hidden: boolean, selector?: string): void {
    this.findElement(el, selector).classList.toggle("hidden", hidden);
  }

  protected get connected(): boolean {
    return this.state.connection === "connected";
  }

  /** Links for a path's folders: the root, then one per component. */
  protected crumbs(path: string, rootLabel: string, link: (path: string) => string): HTMLElement[] {
    const parts = path.split("/").filter(Boolean);
    return [rootLabel, ...parts].map((label, index) => {
      const crumb = this.template<HTMLAnchorElement>("crumb");
      crumb.textContent = label;
      crumb.href = link(parts.slice(0, index).join("/"));
      return crumb;
    });
  }
}

export { href };
