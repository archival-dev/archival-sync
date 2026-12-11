import type { Change, Session } from "../brain";
import { t } from "../copy";
import { bytes, iso, span, time } from "../format";
import { href, View } from "./view";

export class Activity extends View {
  static get id() {
    return "activity";
  }

  get id() {
    return Activity.id;
  }

  showing() {
    return this.connected && this.state.route.screen === "activity";
  }

  private change(change: Change): HTMLElement {
    const el = this.template("change");
    const link = this.findElement(el, ".change-path") as HTMLAnchorElement;
    link.textContent = change.path;
    link.href = href({ screen: "graph", path: change.path, node: change.rev });
    this.setContent(el, t(`kind.${change.kind}`), ".change-kind");
    this.setContent(el, change.size === null ? t("activity.change.deleted") : bytes(change.size), ".change-size");
    this.setContent(el, change.newBytes ? t("activity.change.added", { size: bytes(change.newBytes) }) : "", ".change-added");
    const when = this.findElement(el, ".change-time") as HTMLTimeElement;
    when.dateTime = iso(change.timeMs);
    when.textContent = time(change.timeMs);
    return el;
  }

  private session(session: Session): HTMLElement {
    const el = this.template("session");
    this.setContent(el, session.machine, ".session-machine");
    this.setContent(el, session.user, ".session-user");
    const when = this.findElement(el, ".session-time") as HTMLTimeElement;
    when.dateTime = iso(session.lastMs);
    when.textContent = span(session.firstMs, session.lastMs);
    this.setContent(el, t("activity.session.changes", { count: session.changes.length }), ".session-count");
    this.setContent(el, t("activity.session.added", { size: bytes(session.newBytes) }), ".session-added");
    this.setContent(
      el,
      session.changes.toReversed().map((change) => this.change(change)),
      ".session-changes",
    );
    return el;
  }

  updated() {
    const sessions = this.state.sessions ?? [];
    this.setHidden("activity-empty", this.state.sessions === null || sessions.length > 0);
    this.setContent(
      "activity-sessions",
      sessions.map((session) => this.session(session)),
    );
  }
}
