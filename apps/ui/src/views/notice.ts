import { t } from "../copy";
import { View } from "./view";

export class Notice extends View {
  static get id() {
    return "notice";
  }

  get id() {
    return Notice.id;
  }

  showing() {
    return this.state.notice !== null;
  }

  mount() {
    return [this.eventListener("notice-dismiss", "click", () => this.dispatchEvent("DismissNotice"))];
  }

  updated() {
    const notice = this.state.notice;
    if (notice) {
      this.el("notice-text").textContent = t(`notice.${notice.kind}`);
      this.el("notice-detail").textContent = notice.detail;
    }
  }
}
