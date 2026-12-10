// The examples the add-on docs walk through, built by scripts/build-example.sh: the Today
// view and the Notebook provider, installed as an outside author's packages.
import { after, before, test } from "node:test";

import { By, byText, launch, until } from "./app.mjs";

const examples = new URL("../dist-examples/", import.meta.url).pathname;

let app;
let driver;

before(async () => {
  app = await launch();
  driver = app.driver;
});

after(() => app?.close());

/** Waits for `locator`; a timeout reports what the page shows instead. */
async function find(locator, timeout = 10_000) {
  return driver.wait(until.elementLocated(locator), timeout).catch(async (e) => {
    throw new Error(`${e.message}: ${await driver.executeScript("return document.body.textContent.replace(/\\s+/g, ' ')")}`);
  });
}

/** Installs a package from dist-examples/; `installed` is the toast that confirms it. */
async function install(file, installed) {
  await driver.findElement(By.css('nav.rail button[title="Settings"]')).click();
  await driver.findElement(By.css('dialog[open] input[type="file"]')).sendKeys(`${examples}${file}`);
  const consent = await driver.wait(until.elementLocated(By.css(".consent")), 10_000);
  await consent.findElement(By.css("button.primary")).click();
  await byText(driver, installed, 60_000);
  await driver.findElement(By.css('dialog[open] button[aria-label="Close"]')).click();
}

test("the Today view installs and shows in the rail", async () => {
  await install("org.example.today.zip", "Today 0.1.0 installed");
  await driver.wait(until.elementLocated(By.css('nav.rail button[aria-label="Today"]')), 10_000);
});

test("the Notebook provider signs in an account whose tasks reach the Tasks view", async () => {
  await install("org.example.notebook.zip", "org.example.notebook 0.1.0 installed");
  await driver.findElement(By.css('nav.rail button[aria-label="Accounts"]')).click();
  const address = await find(By.css('dialog[open] input[autocomplete="email"]'));
  await address.sendKeys("you@notebook.example");
  await driver.findElement(By.css("dialog[open] form button.primary")).click();
  const password = await find(By.css('dialog[open] input[type="password"]'));
  await password.sendKeys("anything");
  await driver.findElement(By.css("dialog[open] form button.primary")).click();
  await driver.wait(until.elementLocated(By.css("dialog[open] ul.accounts li")), 10_000);
  await driver.findElement(By.css('dialog[open] button[aria-label="Close"]')).click();

  await driver.findElement(By.css('nav.rail button[aria-label="Tasks"]')).click();
  await driver.switchTo().frame(await driver.findElement(By.css('iframe[title="Tasks"]')));
  try {
    const list = By.xpath('//button[contains(@class, "entry")][.//span[normalize-space(.)="Notebook"]]');
    await driver.wait(until.elementLocated(list), 20_000);
    await driver.findElement(list).click();
    await byText(driver, "Welcome to the notebook");
    // Creating a task goes through the provider's create and the next sync.
    const add = await driver.findElement(By.css("form.add input"));
    await add.sendKeys("Water the plants", "\uE007"); // WebDriver's Enter key
    await find(By.xpath('//*[normalize-space(text())="Water the plants"]'));
  } finally {
    await driver.switchTo().defaultContent();
  }
});
