import { t } from "../copy";
import { View } from "./view";

export class Setup extends View {
  static get id() {
    return "setup";
  }

  get id() {
    return Setup.id;
  }

  showing() {
    const screen = this.state.route.screen;
    return !!this.state.folder && screen !== "settings" && (!this.connected || screen === "setup");
  }

  private fields(form: string): (name: string) => string {
    const { elements } = this.el<HTMLFormElement>(form);
    return (name) => (elements.namedItem(name) as HTMLInputElement).value.trim();
  }

  mount() {
    return [
      this.eventListener("setup-choose", "click", () => this.dispatchEvent("ChooseFolder")),
      this.eventListener("setup-open", "click", () => this.dispatchEvent("OpenFolder")),
      this.eventListener("setup-bucket-form", "submit", (event) => {
        event.preventDefault();
        const field = this.fields("setup-bucket-form");
        const bucket = {
          endpoint: field("endpoint"),
          region: field("region"),
          bucket: field("bucket"),
          prefix: field("prefix"),
          accessKeyId: field("accessKeyId"),
          secretAccessKey: field("secretAccessKey"),
          sessionToken: null,
        };
        this.dispatchEvent({ ConnectBucket: { machine: field("machine"), user: field("user"), bucket } });
      }),
      this.eventListener("setup-join-form", "submit", (event) => {
        event.preventDefault();
        const field = this.fields("setup-join-form");
        this.dispatchEvent({ JoinNetwork: { machine: field("machine") } });
      }),
    ];
  }

  updated() {
    const folder = this.state.folder;
    if (!folder) {
      return;
    }
    const { chosen, settingUp, cloud } = folder;
    this.setHidden("setup-folders", folder.folders.length === 0);
    this.el("setup-folder").textContent = chosen ?? t("setup.folder.none");
    this.el<HTMLButtonElement>("setup-choose").disabled = settingUp;
    this.el<HTMLButtonElement>("setup-open").disabled = !chosen || settingUp;
    this.setHidden("setup-bucket", cloud);
    this.setHidden("setup-join", !cloud);
    const bucket = this.el<HTMLButtonElement>("setup-bucket-submit");
    bucket.disabled = !chosen || settingUp;
    bucket.textContent = t(settingUp ? "setup.bucket.connecting" : "setup.bucket.submit");
    const join = this.el<HTMLButtonElement>("setup-join-submit");
    join.disabled = !chosen || settingUp;
    join.textContent = t(settingUp ? "setup.join.waiting" : "setup.join");
  }
}
