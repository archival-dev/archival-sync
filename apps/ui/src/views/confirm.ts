import { t } from "../copy";
import type { Confirmation } from "../brain";
import { View } from "./view";

function question(confirming: Confirmation): string {
  switch (confirming.kind) {
    case "reset":
      return t("confirm.reset", { path: confirming.path });
    case "promote":
      return t("confirm.promote", { path: confirming.path });
    case "resetFolder":
      return t("confirm.reset-folder", { path: confirming.path });
    case "removeFolder":
      return t("confirm.remove-folder", { path: confirming.path });
    case "removeMember":
      return t("confirm.remove-member", { email: confirming.email });
    case "revokeDevice":
      return t("confirm.revoke-device", { name: confirming.name });
    case "deleteNetwork":
      return t("confirm.delete-network", { name: confirming.name });
    case "leaveNetwork":
      return t("confirm.leave-network", { name: confirming.name });
    case "offerNetwork":
      return t("confirm.offer-network", { email: confirming.email });
    case "acceptNetwork":
      return t("confirm.accept-network", { name: confirming.name });
    case "deleteAccount":
      return t("confirm.delete-account");
  }
}

/** What the person types before a confirmation goes ahead, where it asks for that. */
function typed(confirming: Confirmation): string | null {
  return confirming.kind === "deleteNetwork" ? confirming.name : null;
}

export class Confirm extends View {
  static get id() {
    return "confirm";
  }

  get id() {
    return Confirm.id;
  }

  showing() {
    return this.state.confirming !== null;
  }

  mount() {
    return [
      this.eventListener("confirm-ok", "click", () => this.dispatchEvent("Confirm")),
      this.eventListener("confirm-cancel", "click", () => this.dispatchEvent("Cancel")),
      this.eventListener("confirm-typed-input", "input", () => this.updated()),
    ];
  }

  updated() {
    const confirming = this.state.confirming;
    const input = this.el<HTMLInputElement>("confirm-typed-input");
    if (!confirming) {
      input.value = "";
      return;
    }
    const expected = typed(confirming);
    this.el("confirm-question").textContent = question(confirming);
    this.setHidden("confirm-typed", expected === null);
    this.el("confirm-typed-label").textContent = expected === null ? "" : t("confirm.typed", { text: expected });
    this.el<HTMLButtonElement>("confirm-ok").disabled = expected !== null && input.value.trim() !== expected;
  }
}
