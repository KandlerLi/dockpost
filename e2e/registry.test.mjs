// The add-on registry, served from this process: listing, install, an update that asks for
// more, a package that does not match its entry, and a revoked key.
import assert from "node:assert/strict";
import { readFileSync } from "node:fs";
import { createServer } from "node:http";
import { after, before, test } from "node:test";

import { By, byText, fixtures, launch, until } from "./app.mjs";

let app;
let driver;
let server;

/** The index the app reads: Notes 1.0.0 and a verified 1.1.0 that reaches a new host. */
/** A key as `stillpost-package keygen` prints it, quoted for addon.toml. */
const key = (name) => readFileSync(`${fixtures}/${name}.pub`, "utf8").trim().replaceAll('"', "");

function index(base) {
  const entry = (name, verified) => ({
    ...JSON.parse(readFileSync(`${fixtures}/${name}.release.json`, "utf8")),
    url: `${base}/${name}.zip`,
    verified,
  });
  const notes = { id: "org.example.notes", name: "Notes", description: "Notes for the e2e tests.", key: key("author"), source: base };
  return {
    addons: [
      { ...notes, versions: [entry("signed", false), entry("update", true)] },
      // Points at a real package, but its checksum is not that package's.
      { ...notes, id: "org.example.broken", name: "Broken", versions: [{ ...entry("signed", false), sha256: "0".repeat(64) }] },
    ],
    revokedKeys: [key("other")],
  };
}

before(async () => {
  server = createServer((request, response) => {
    if (request.url === "/index.json") {
      response.setHeader("Content-Type", "application/json");
      response.end(JSON.stringify(index(`http://127.0.0.1:${server.address().port}`)));
    } else {
      try {
        response.end(readFileSync(`${fixtures}${request.url}`));
      } catch {
        response.statusCode = 404;
        response.end();
      }
    }
  });
  await new Promise((resolve) => server.listen(0, "127.0.0.1", resolve));
  process.env.STILLPOST_REGISTRY = `http://127.0.0.1:${server.address().port}/index.json`;
  app = await launch();
  driver = app.driver;
  await driver.findElement(By.css('nav.rail button[title="Settings"]')).click();
  await byText(driver, "Available add-ons");
});

after(async () => {
  await app?.close();
  server?.close();
});

const row = (name) => driver.wait(until.elementLocated(By.xpath(`//ul[contains(@class, "registry")]/li[contains(., "${name}")]`)), 10_000);
const consent = () => driver.wait(until.elementLocated(By.css(".consent")), 10_000);

test("the registry lists the newest version, marked verified", async () => {
  const notes = await row("Notes");
  assert.match(await notes.getText(), /1\.1\.0/);
  assert.match(await notes.getText(), /Verified/);
  assert.equal(await notes.findElement(By.css("button")).getText(), "Install");
});

test("after installing 1.0.0 from a file, the registry offers the update", async () => {
  await driver.findElement(By.css('dialog input[type="file"]')).sendKeys(`${fixtures}/signed.zip`);
  await (await consent()).findElement(By.css("button.primary")).click();
  await byText(driver, "Notes 1.0.0 installed");
  await driver.wait(async () => (await (await row("Notes")).getText()).includes("Update to 1.1.0"), 10_000);
});

test("an update that asks for more waits for consent, and Cancel keeps 1.0.0", async () => {
  await (await row("Notes")).findElement(By.css("button")).click();
  const dialog = await consent();
  assert.match(await dialog.getText(), /Update from 1\.0\.0 to 1\.1\.0/);
  assert.match(await dialog.getText(), /Reach api\.example\.com\s*new/);
  await dialog.findElement(By.xpath('.//button[normalize-space(.)="Cancel"]')).click();
  const installed = await driver.findElement(By.xpath('//ul[contains(@class, "addons") and not(contains(@class, "registry"))]/li[contains(., "Notes")]'));
  assert.match(await installed.getText(), /1\.0\.0/);
});

test("agreeing installs the update from the registry", async () => {
  await (await row("Notes")).findElement(By.css("button")).click();
  await (await consent()).findElement(By.css("button.primary")).click();
  await byText(driver, "Notes 1.1.0 installed");
  await driver.wait(async () => (await (await row("Notes")).getText()).includes("Installed"), 10_000);
});

test("a download that does not match its entry is refused", async () => {
  await (await row("Broken")).findElement(By.css("button")).click();
  await byText(driver, "its checksum differs");
  assert.equal((await driver.findElements(By.css(".consent"))).length, 0);
});

test("a package signed by a revoked key is refused, even from a file", async () => {
  await driver.findElement(By.css('dialog input[type="file"]')).sendKeys(`${fixtures}/other-key.zip`);
  await byText(driver, "its author's key was revoked");
});
