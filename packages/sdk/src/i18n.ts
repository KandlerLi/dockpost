/** Strings per language: `{ en: { "list.empty": "No messages." }, de: { ... } }`. */
export type Catalogs = Record<string, Record<string, string>>;

/**
 * The language to use from `available` for a user who wants `wanted`: the same tag, else its
 * base language (`de` for `de-AT`), else English.
 */
export function resolveLanguage(wanted: string, available: readonly string[]): string {
  const lower = available.map((a) => a.toLowerCase());
  const tag = wanted.toLowerCase();
  const match = lower.indexOf(tag) >= 0 ? lower.indexOf(tag) : lower.indexOf(tag.split("-")[0]!);
  return match >= 0 ? available[match]! : "en";
}

/**
 * A `t(key, params)` for `language`. Missing keys fall back to English, then to the key.
 * `{name}` in a string is replaced by `params.name`; a numeric `params.count` picks the
 * plural form `key.one`, `key.other`, … when the catalog has them.
 */
export function translate(catalogs: Catalogs, language: string) {
  const resolved = resolveLanguage(language, Object.keys(catalogs));
  const strings = catalogs[resolved] ?? {};
  const english = catalogs.en ?? {};
  const plurals = new Intl.PluralRules(resolved);
  return (key: string, params: Record<string, string | number> = {}): string => {
    const lookup = (k: string) => strings[k] ?? english[k];
    const plural = typeof params.count === "number" ? lookup(`${key}.${plurals.select(params.count)}`) : undefined;
    const text = plural ?? lookup(key) ?? key;
    return text.replace(/\{(\w+)\}/g, (whole, name: string) => (name in params ? String(params[name]) : whole));
  };
}

/**
 * What to show for a failed call: the catalog's `error.<code>` with the error's values, else
 * the English message the error carries.
 */
export function errorText(t: (key: string, params?: Record<string, string>) => string, error: unknown): string {
  if (typeof error === "object" && error !== null && "code" in error && "message" in error) {
    const { code, message, values } = error as { code: string; message: string; values?: Record<string, string> };
    const key = `error.${code}`;
    const text = t(key, values ?? {});
    return text === key ? message : text;
  }
  return error instanceof Error ? error.message : String(error);
}
