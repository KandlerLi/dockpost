import { resolveLanguage, translate } from "@stillpost/sdk/i18n";

import de from "./locales/de.json";
import en from "./locales/en.json";

/** The languages the shell itself comes in. */
export const CATALOGS = { en, de };

const KEY = "stillpost.language";

/** The user's choice; null follows the system. */
export const language = $state({ chosen: localStorage.getItem(KEY) });

export const systemLanguage = () => navigator.language || "en";

/** The language the user wants, before any add-on resolves it against its own. */
export const wanted = () => language.chosen ?? systemLanguage();

export function chooseLanguage(tag: string | null): void {
  language.chosen = tag;
  if (tag) localStorage.setItem(KEY, tag);
  else localStorage.removeItem(KEY);
}

/** A shell string in the current language; reactive where Svelte reads it. */
export const t = (key: string, params?: Record<string, string | number>) => translate(CATALOGS, wanted())(key, params);

/** The language a view gets: the wanted one if its manifest lists it, else its base or English. */
export const viewLanguage = (languages: readonly string[]) => resolveLanguage(wanted(), languages);

/** A language's own name, such as "Deutsch". */
export const languageName = (tag: string) => new Intl.DisplayNames([tag], { type: "language" }).of(tag) ?? tag;
