import en from "../copy/en.json";

const ATTRIBUTES: [string, string][] = [
  ["data-copy-placeholder", "placeholder"],
  ["data-copy-label", "aria-label"],
  ["data-copy-title", "title"],
];

export function copier<Table extends Record<string, string>>(table: Table) {
  /**
   * The copy for `key`, with each `{name}` replaced from `values`. Copy written as
   * `one | other` uses the first form when `values.count` is 1.
   */
  const t = (key: keyof Table, values: Record<string, string | number> = {}): string => {
    const forms = table[key]!.split(" | ");
    const form = forms.length === 2 && values["count"] !== 1 ? forms[1]! : forms[0]!;
    return form.replace(/\{(\w+)\}/g, (token, name: string) => (name in values ? String(values[name]) : token));
  };

  /** Fill every element marked with `data-copy` (text) or `data-copy-<attribute>`. */
  const applyCopy = (root: ParentNode): void => {
    for (const el of root.querySelectorAll<HTMLElement>("[data-copy]")) {
      el.textContent = t(el.dataset["copy"] as keyof Table);
    }
    for (const [marker, attribute] of ATTRIBUTES) {
      for (const el of root.querySelectorAll<HTMLElement>(`[${marker}]`)) {
        el.setAttribute(attribute, t(el.getAttribute(marker) as keyof Table));
      }
    }
  };

  return { t, applyCopy };
}

export { en };

export type CopyKey = keyof typeof en;

export const { t } = copier(en);
