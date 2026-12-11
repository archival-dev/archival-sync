const UNITS = ["byte", "kilobyte", "megabyte", "gigabyte", "terabyte"] as const;

export function bytes(count: number): string {
  let unit = 0;
  let value = count;
  while (value >= 1000 && unit < UNITS.length - 1) {
    value /= 1000;
    unit += 1;
  }
  return new Intl.NumberFormat(undefined, {
    style: "unit",
    unit: UNITS[unit],
    unitDisplay: "narrow",
    maximumFractionDigits: unit === 0 || value >= 100 ? 0 : 1,
  }).format(value);
}

const dollars = new Intl.NumberFormat(undefined, { style: "currency", currency: "USD" });

export function money(cents: number): string {
  return dollars.format(cents / 100);
}

const moment = new Intl.DateTimeFormat(undefined, { dateStyle: "medium", timeStyle: "short" });

export function time(ms: number): string {
  return moment.format(ms);
}

const date = new Intl.DateTimeFormat(undefined, { dateStyle: "long" });

export function day(ms: number): string {
  return date.format(ms);
}

export function span(firstMs: number, lastMs: number): string {
  return moment.formatRange(firstMs, lastMs);
}

export function iso(ms: number): string {
  return new Date(ms).toISOString();
}

export function shortHash(hash: string): string {
  return hash.slice(0, 10);
}
