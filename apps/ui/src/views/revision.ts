import type { Node as GraphNode } from "../brain";
import { t } from "../copy";
import { bytes, iso, time } from "../format";
import { href, View } from "./view";

export class Revision extends View {
  static get id() {
    return "revision";
  }

  get id() {
    return Revision.id;
  }

  private get node(): GraphNode | null {
    const { route, graph } = this.state;
    if (route.screen !== "graph" || graph?.path !== route.path) {
      return null;
    }
    return graph.nodes.find((node) => node.id === route.node) ?? null;
  }

  showing() {
    return this.connected && this.node !== null;
  }

  mount() {
    const on = (id: string, act: (path: string, node: GraphNode, size: number) => void) =>
      this.eventListener(id, "click", () => {
        const node = this.node;
        if (node && this.state.graph) {
          act(this.state.graph.path, node, node.size ?? 0);
        }
      });
    return [
      on("revision-download", (path, node, size) => this.dispatchEvent({ Download: { path, size, at: { Rev: node.id } } })),
      on("revision-reset", (path, node) => this.dispatchEvent({ Reset: { path, rev: node.id } })),
      on("revision-promote", (path, node) => this.dispatchEvent({ Promote: { path, rev: node.id } })),
      on("revision-reset-folder", (path, node) => this.dispatchEvent({ ResetFolder: { path, commit: node.commit } })),
      on("revision-check-out", (path, node) => this.dispatchEvent({ CheckOut: { path, rev: node.id } })),
      on("revision-return", (path) => this.dispatchEvent({ ReturnToMain: { path } })),
    ];
  }

  updated() {
    const { graph, pins, working, readOnly } = this.state;
    const node = this.node;
    if (!node || !graph) {
      return;
    }
    const file = !graph.folder;
    const folder = file ? graph.path.split("/").slice(0, -1).join("/") : graph.path;
    this.el<HTMLAnchorElement>("revision-close").href = href({ screen: "graph", path: graph.path, node: null });
    this.el("revision-path").textContent = graph.path || t("graph.root");
    this.el("revision-id").textContent = node.id;
    const when = this.el<HTMLTimeElement>("revision-time");
    when.dateTime = iso(node.timeMs);
    when.textContent = time(node.timeMs);
    this.el("revision-machine").textContent = node.machine;
    this.el("revision-user").textContent = node.user;
    this.el("revision-kind").textContent = t(`kind.${node.kind}`);
    this.el("revision-size").textContent = file
      ? node.size === null
        ? t("revision.deleted")
        : bytes(node.size)
      : t("revision.files", { count: node.paths });
    this.el<HTMLAnchorElement>("revision-browse").href = href({ screen: "browser", commit: node.commit, path: folder });

    const pinned = file ? pins?.[graph.path] : undefined;
    const visible: Record<string, boolean> = {
      "revision-download": file && node.size !== null,
      "revision-reset": !readOnly && file && node.onMain && !node.head,
      "revision-promote": !readOnly && file && node.tip,
      "revision-reset-folder": !readOnly && !file && node.row > 0,
      "revision-check-out": file && pins !== null && node.size !== null && pinned !== node.id,
      "revision-return": pinned !== undefined,
    };
    for (const [id, shown] of Object.entries(visible)) {
      const button = this.el<HTMLButtonElement>(id);
      button.classList.toggle("hidden", !shown);
      button.disabled = working !== null;
    }
  }
}
