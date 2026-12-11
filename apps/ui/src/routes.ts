import type { Route } from "./brain";

const encodePath = (path: string) => path.split("/").filter(Boolean).map(encodeURIComponent).join("/");
const decodePath = (parts: string[]) => parts.filter(Boolean).map(decodeURIComponent).join("/");

export function href(route: Route): string {
  switch (route.screen) {
    case "activity":
      return "#/activity";
    case "browser":
      return `#/browse/${route.commit ?? "main"}/${encodePath(route.path)}`;
    case "graph":
      return `#/graph/${encodePath(route.path)}${route.node ? `?node=${route.node}` : ""}`;
    case "members":
      return "#/members";
    case "usage":
      return "#/usage";
    case "invoices":
      return "#/invoices";
    case "settings":
      return "#/settings";
    case "setup":
      return "#/setup";
  }
}

export function parseRoute(hash: string): Route {
  const [path = "", query = ""] = hash.replace(/^#\/?/, "").split("?");
  const [screen = "", ...rest] = path.split("/");
  switch (screen) {
    case "browse": {
      const [commit, ...parts] = rest;
      return { screen: "browser", commit: !commit || commit === "main" ? null : commit, path: decodePath(parts) };
    }
    case "graph":
      return { screen: "graph", path: decodePath(rest), node: new URLSearchParams(query).get("node") };
    case "members":
      return { screen: "members" };
    case "usage":
      return { screen: "usage" };
    case "invoices":
      return { screen: "invoices" };
    case "settings":
      return { screen: "settings" };
    case "setup":
      return { screen: "setup" };
    default:
      return { screen: "activity" };
  }
}
