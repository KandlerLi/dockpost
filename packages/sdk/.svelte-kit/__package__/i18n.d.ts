/** Strings per language: `{ en: { "list.empty": "No messages." }, de: { ... } }`. */
export type Catalogs = Record<string, Record<string, string>>;
/**
 * The language to use from `available` for a user who wants `wanted`: the same tag, else its
 * base language (`de` for `de-AT`), else English.
 */
export declare function resolveLanguage(wanted: string, available: readonly string[]): string;
/**
 * A `t(key, params)` for `language`. Missing keys fall back to English, then to the key.
 * `{name}` in a string is replaced by `params.name`; a numeric `params.count` picks the
 * plural form `key.one`, `key.other`, … when the catalog has them.
 */
export declare function translate(catalogs: Catalogs, language: string): (key: string, params?: Record<string, string | number>) => string;
/**
 * What to show for a failed call: the catalog's `error.<code>` with the error's values, else
 * the English message the error carries.
 */
export declare function errorText(t: (key: string, params?: Record<string, string>) => string, error: unknown): string;
