import type { Graph, Node as GraphNode } from "../brain";
import { t } from "../copy";
import { bytes, iso, time } from "../format";
import { href, View } from "./view";

const ROW = 36;
const LANE = 20;
const SVG = "http://www.w3.org/2000/svg";
const LANE_COLORS = 8;

const x = (lane: number) => LANE / 2 + lane * LANE;
const y = (row: number) => ROW / 2 + row * ROW;

function svg<K extends keyof SVGElementTagNameMap>(tag: K, attrs: Record<string, string | number>): SVGElementTagNameMap[K] {
  const el = document.createElementNS(SVG, tag);
  for (const [name, value] of Object.entries(attrs)) {
    el.setAttribute(name, String(value));
  }
  return el;
}

function lines(graph: Graph): SVGSVGElement {
  const width = graph.lanes.length * LANE;
  const height = graph.nodes.length * ROW;
  const root = svg("svg", { width, height, viewBox: `0 0 ${width} ${height}` });
  const byRow = new Map(graph.nodes.map((node) => [node.row, node]));
  for (const node of graph.nodes) {
    for (const parentRow of node.parents) {
      const parent = byRow.get(parentRow);
      if (!parent) {
        continue;
      }
      const [x1, y1, x2, y2] = [x(node.lane), y(node.row), x(parent.lane), y(parent.row)];
      const bend = y1 + ROW / 2;
      const d = x1 === x2 ? `M${x1} ${y1}V${y2}` : `M${x1} ${y1}C${x1} ${bend} ${x2} ${bend} ${x2} ${y1 + ROW}V${y2}`;
      root.append(svg("path", { d, class: `edge lane-${(node.lane || parent.lane) % LANE_COLORS}` }));
    }
  }
  for (const node of graph.nodes) {
    const classes = ["node", `lane-${node.lane % LANE_COLORS}`];
    if (node.head) classes.push("node-head");
    if (node.tip) classes.push("node-tip");
    if (node.detached) classes.push("node-detached");
    root.append(svg("circle", { cx: x(node.lane), cy: y(node.row), r: node.head ? 6 : 4.5, class: classes.join(" ") }));
  }
  return root;
}

export class GraphView extends View {
  static get id() {
    return "graph";
  }

  get id() {
    return GraphView.id;
  }

  showing() {
    return this.connected && this.state.route.screen === "graph";
  }

  private row(graph: Graph, node: GraphNode, band: boolean, selected: string | null): HTMLElement {
    const el = this.template("row");
    el.classList.toggle("band", band);
    const link = this.findElement(el, ".row-link") as HTMLAnchorElement;
    link.href = href({ screen: "graph", path: graph.path, node: node.id });
    if (node.id === selected) {
      link.setAttribute("aria-current", "true");
    }
    const when = this.findElement(el, ".row-time") as HTMLTimeElement;
    when.dateTime = iso(node.timeMs);
    when.textContent = time(node.timeMs);
    this.setContent(el, node.machine, ".row-machine");
    this.setContent(el, node.user, ".row-user");
    this.setContent(el, t(`kind.${node.kind}`), ".row-kind");
    const detail = graph.folder
      ? t("graph.row.files", { count: node.paths })
      : node.size === null
        ? t("graph.row.deleted")
        : bytes(node.size);
    this.setContent(el, detail, ".row-detail");
    this.setHidden(el, !node.head, ".row-head");
    this.setHidden(el, !node.tip, ".row-unmerged");
    this.setHidden(el, !node.detached, ".row-detached");
    this.setHidden(el, graph.folder || this.state.pins?.[graph.path] !== node.id, ".row-checked-out");
    return el;
  }

  updated() {
    const route = this.state.route;
    if (route.screen !== "graph") {
      return;
    }
    const { path } = route;
    this.setContent(
      "graph-crumbs",
      this.crumbs(path, t("graph.root"), (folder) => href({ screen: "graph", path: folder, node: null })),
    );
    const loaded = this.state.graph?.path === path ? this.state.graph : null;
    const folder = loaded?.folder ? path : path.split("/").slice(0, -1).join("/");
    this.el<HTMLAnchorElement>("graph-browse").href = href({ screen: "browser", commit: null, path: folder });

    const graph: Graph = loaded ?? { path, folder: true, lanes: [], nodes: [] };
    this.setHidden("graph-empty", !loaded || graph.nodes.length > 0);
    this.setContent(
      "graph-lanes",
      graph.lanes.map((name, lane) => {
        const el = this.template("lane");
        this.findElement(el, ".lane-dot").classList.add(`lane-${lane % LANE_COLORS}`);
        this.setContent(el, name, ".lane-name");
        return el;
      }),
    );
    this.setContent("graph-lines", lines(graph));
    this.el("graph-rows").style.setProperty("--row", `${ROW}px`);
    let band = false;
    this.setContent(
      "graph-rows",
      graph.nodes.map((node, index) => {
        if (index > 0 && graph.nodes[index - 1]?.session !== node.session) {
          band = !band;
        }
        return this.row(graph, node, band, route.node);
      }),
    );
  }
}
