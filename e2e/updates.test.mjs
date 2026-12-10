// The update notice against a feed of the test's own, signed with a test key.
import assert from "node:assert/strict";
import { readFileSync } from "node:fs";
import { createServer } from "node:http";
import { after, before, test } from "node:test";

import { By, fixtures, launch, until } from "./app.mjs";

let app;
let driver;
let server;

before(async () => {
  server = createServer((request, response) => {
    const base = `http://127.0.0.1:${server.address().port}`;
    if (request.url === "/latest.json") {
      response.setHeader("Content-Type", "application/json");
      const platform = { signature: readFileSync(`${fixtures}/update.bin.sig`, "utf8"), url: `${base}/update.bin` };
      response.end(JSON.stringify({ version: "99.0.0", notes: "", pub_date: new Date().toISOString(), platforms: { "linux-x86_64": platform } }));
    } else if (request.url === "/update.bin") {
      response.end(readFileSync(`${fixtures}/update.bin`));
    } else {
      response.statusCode = 404;
      response.end();
    }
  });
  await new Promise((resolve) => server.listen(0, "127.0.0.1", resolve));
  process.env.STILLPOST_UPDATE_URL = `http://127.0.0.1:${server.address().port}/latest.json`;
  process.env.STILLPOST_UPDATE_KEY = readFileSync(`${fixtures}/updater.key.pub`, "utf8").trim();
  app = await launch();
  driver = app.driver;
});

after(async () => {
  await app?.close();
  server?.close();
});

test("a newer release shows at start, and a package that does not match its signature is refused", async () => {
  const notice = await driver.wait(until.elementLocated(By.css('section[aria-label="Update"]')), 15_000);
  assert.match(await notice.getText(), /Stillpost 99\.0\.0 is available/);
  await notice.findElement(By.xpath('.//button[normalize-space(.)="Install and restart"]')).click();
  const error = await driver.wait(until.elementLocated(By.css('section[aria-label="Update"] [role="alert"]')), 15_000);
  assert.match(await error.getText(), /The update failed/);
  assert.match(await error.getText(), /signature|verif/i);
  await driver.findElement(By.css("nav.rail"));
});
