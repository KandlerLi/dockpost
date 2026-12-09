import { errorText, translate } from "@stillpost/sdk";

import de from "../locales/de.json";
import en from "../locales/en.json";

/** The view's language, one of the manifest's `languages`; main.ts keeps it current. */
export const lang = $state({ current: "en" });

export const t = (key: string, params?: Record<string, string | number>) => translate({ en, de }, lang.current)(key, params);

/** What to show for a failed call, translated where the code is known. */
export const errorMessage = (error: unknown) => errorText(t, error);
