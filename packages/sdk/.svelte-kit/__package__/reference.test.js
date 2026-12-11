import { describe, expect, it } from "vitest";
import page from "../../../docs/addons/sdk.md?raw";
import { client } from "./index";
import source from "./index.ts?raw";
/** The `### name` headings of docs/addons/sdk.md, by the `## section` they are in. */
function documented() {
    const sections = new Map();
    let section = "";
    for (const line of page.split("\n")) {
        if (line.startsWith("## "))
            section = line.slice(3);
        else if (line.startsWith("### "))
            sections.set(section, [...(sections.get(section) ?? []), line.slice(4).replace(/\(\)$/, "")]);
    }
    return sections;
}
describe("the SDK reference", () => {
    it("documents every call the client has, and no other", () => {
        const sdk = client(new MessageChannel().port1);
        const calls = Object.entries(sdk)
            .filter(([, value]) => typeof value === "object" && value !== null)
            .flatMap(([namespace, methods]) => Object.keys(methods).map((m) => `${namespace}.${m}`));
        const docs = documented();
        const namespaces = new Set(calls.map((c) => c.split(".")[0]));
        const listed = [...namespaces].flatMap((n) => docs.get(n ?? "") ?? []);
        expect(listed.sort()).toEqual(calls.sort());
    });
    it("documents every event, and no other", () => {
        const block = source.slice(source.indexOf("export interface Events {"), source.indexOf("export interface Dockpost {"));
        const events = [...block.matchAll(/^\s+"?([\w.]+)"?: \{/gm)].map((m) => m[1]);
        expect((documented().get("Events") ?? []).sort()).toEqual(events.sort());
    });
});
