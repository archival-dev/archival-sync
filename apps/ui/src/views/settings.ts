import { t } from "../copy";
import { bytes, money, time } from "../format";
import { View } from "./view";

/** The folders this machine keeps synced. */
export class Settings extends View {
  static get id() {
    return "settings";
  }

  get id() {
    return Settings.id;
  }

  showing() {
    return !!this.state.folder && this.state.route.screen === "settings";
  }

  mount() {
    return [
      this.eventListener("settings-badges-open", "click", () => this.dispatchEvent("OpenBadgeSettings")),
      this.eventListener("settings-folders", "click", (event) => {
        const target = event.target as HTMLElement;
        const path = target.closest<HTMLElement>("[data-path]")?.dataset["path"];
        if (path && target.closest(".folder-remove")) {
          this.dispatchEvent({ RemoveFolder: { path } });
        } else if (path && target.closest(".folder-show")) {
          this.dispatchEvent({ ShowFolder: { path } });
        }
      }),
    ];
  }

  updated() {
    const folder = this.state.folder;
    if (!folder) {
      return;
    }
    this.setHidden("settings-badges", folder.badges !== false);
    const { billing } = folder;
    this.setHidden("settings-plan", !billing);
    if (billing) {
      const paid = billing.plan === "paid";
      const stored = bytes(billing.bytes);
      const total = money(billing.billCents ?? 0);
      this.el("settings-plan-name").textContent = t(`settings.plan.${billing.plan}`);
      this.el("settings-plan-usage").textContent = paid
        ? t("settings.plan.usage.paid", { stored, included: bytes(billing.includedBytes) })
        : t("settings.plan.usage.free", { stored, limit: bytes(billing.freeBytes) });
      this.setHidden("settings-plan-bill", !paid);
      this.el("settings-plan-bill").textContent =
        billing.extraBlocks === 0
          ? t("settings.plan.bill", { total })
          : t("settings.plan.bill.extra", {
              total,
              blocks: String(billing.extraBlocks),
              size: bytes(billing.blockBytes),
            });
      this.setHidden("settings-plan-standing", billing.standing === "ok");
      if (billing.standing !== "ok") {
        this.el("settings-plan-standing").textContent = t(`settings.plan.standing.${billing.standing}`);
      }
    }
    this.setHidden("settings-folders-empty", folder.folders.length > 0);
    this.setContent(
      "settings-folders",
      folder.folders.map(({ path, synced, replaced }) => {
        const el = this.template("synced-folder");
        this.setData(el, { path });
        this.setContent(el, path, ".folder-path");
        const status = this.findElement(el, ".folder-status");
        status.textContent = synced.removed
          ? t("nav.removed")
          : synced.error
            ? t("nav.sync-failed")
            : synced.atMs === null
            ? ""
            : t("nav.synced", { time: time(synced.atMs) });
        status.title = synced.error ?? "";
        this.setContent(el, replaced ? t("settings.folders.replaced", { count: String(replaced) }) : "", ".folder-replaced");
        this.setHidden(el, path !== folder.path, ".folder-shown");
        this.setHidden(el, path === folder.path, ".folder-show");
        return el;
      }),
    );
  }
}
