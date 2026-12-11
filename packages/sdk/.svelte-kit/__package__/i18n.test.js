import { describe, expect, it } from "vitest";
import { resolveLanguage, translate } from "./i18n";
describe("languages", () => {
    it("fall back to the base language, then to English", () => {
        expect(resolveLanguage("de-AT", ["en", "de"])).toBe("de");
        expect(resolveLanguage("pt-br", ["en", "pt-BR"])).toBe("pt-BR");
        expect(resolveLanguage("fr", ["en", "de"])).toBe("en");
    });
    it("translate with English for missing strings and plural forms", () => {
        const t = translate({
            en: { hello: "Hello {name}", "folders.one": "{count} folder", "folders.other": "{count} folders", only: "Only English" },
            de: { hello: "Hallo {name}", "folders.one": "{count} Ordner", "folders.other": "{count} Ordner" },
        }, "de-DE");
        expect(t("hello", { name: "Jane" })).toBe("Hallo Jane");
        expect(t("folders", { count: 1 })).toBe("1 Ordner");
        expect(t("only")).toBe("Only English");
        expect(t("missing")).toBe("missing");
        expect(translate({ en: { "folders.one": "{count} folder", "folders.other": "{count} folders" } }, "fr")("folders", { count: 2 })).toBe("2 folders");
    });
});
