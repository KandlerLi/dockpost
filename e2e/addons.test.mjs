import assert from "node:assert/strict";
import { after, before, test } from "node:test";

import { By, byText, fixtures, launch, until } from "./app.mjs";

let app;
let driver;

before(async () => {
  app = await launch();
  driver = app.driver;
  await driver.findElement(By.css('nav.rail button[title="Settings"]')).click();
  await byText(driver, "Install from file");
});

after(() => app?.close());

/** Picks a package in the settings, as "Install from file…" does. */
async function pick(name) {
  const input = await driver.findElement(By.css('dialog input[type="file"]'));
  await input.sendKeys(`${fixtures}/${name}.zip`);
}

const notesInRail = () => driver.findElements(By.css('nav.rail button[aria-label="Notes"]'));

test("a signed package shows its key, installs, and shows its icon in the rail", async () => {
  await pick("signed");
  await byText(driver, "Signed by the author");
  await driver.findElement(By.css(".consent button.primary")).click();
  await driver.wait(async () => (await notesInRail()).length === 1, 10_000);
  const [button] = await notesInRail();
  assert.equal((await button.findElements(By.css(".icon"))).length, 1);
});

test("the same package again installs without asking", async () => {
  await pick("signed");
  await byText(driver, "Notes 1.0.0 installed");
  assert.equal((await driver.findElements(By.css(".consent"))).length, 0);
});

test("an update signed by another key warns before it installs", async () => {
  await pick("other-key");
  await byText(driver, "Signed by a different author key");
  await driver.findElement(By.xpath('//section[@class and contains(@class,"consent")]//button[normalize-space(.)="Cancel"]')).click();
  await driver.wait(async () => (await driver.findElements(By.css(".consent"))).length === 0, 5_000);
});

test("an unsigned package warns before it installs", async () => {
  await pick("unsigned");
  await byText(driver, "Not signed");
  await driver.findElement(By.xpath('//section[contains(@class,"consent")]//button[normalize-space(.)="Cancel"]')).click();
});

test("a tampered package is refused", async () => {
  await pick("tampered");
  await byText(driver, "This is not a Stillpost add-on package");
  assert.equal((await driver.findElements(By.css(".consent"))).length, 0);
});

test("removing the add-on takes it out of the rail", async () => {
  const remove = By.xpath('//ul[@class and contains(@class,"addons")]//li[contains(., "Notes")]//button');
  await driver.findElement(remove).click();
  await byText(driver, "Remove with its data?");
  await driver.findElement(remove).click();
  await driver.wait(async () => (await notesInRail()).length === 0, 10_000);
});
