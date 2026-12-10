// Against the server scripts/stalwart-test-server.sh starts; skipped unless STILLPOST_E2E_STALWART is set.
import assert from "node:assert/strict";
import { after, before, test } from "node:test";

import { By, launch, until } from "./app.mjs";

const SERVER = "http://localhost:8080";
const USER = "jane@example.com";
const PASSWORD = process.env.STILLPOST_STALWART_PASSWORD ?? "stillpost-test";
const SUBJECT = `Planning meeting ${Date.now()}`;
const skip = !process.env.STILLPOST_E2E_STALWART && "needs STILLPOST_E2E_STALWART and the Stalwart test server";

let app;
let driver;

/** One JMAP request as the test account. */
async function jmap(calls) {
  const auth = { Authorization: `Basic ${Buffer.from(`${USER}:${PASSWORD}`).toString("base64")}` };
  const session = await (await fetch(`${SERVER}/.well-known/jmap`, { headers: auth })).json();
  const account = session.primaryAccounts["urn:ietf:params:jmap:mail"];
  const response = await fetch(session.apiUrl, {
    method: "POST",
    headers: { ...auth, "Content-Type": "application/json" },
    body: JSON.stringify({
      using: ["urn:ietf:params:jmap:core", "urn:ietf:params:jmap:mail"],
      methodCalls: calls.map(([name, args], i) => [name, { accountId: account, ...args }, String(i)]),
    }),
  });
  return (await response.json()).methodResponses.map(([, result]) => result);
}

/** Puts a message into the Inbox, and makes sure an Archive folder exists. */
async function seed() {
  const [{ list }] = await jmap([["Mailbox/get", {}]]);
  const inbox = list.find((m) => m.role === "inbox").id;
  if (!list.some((m) => m.role === "archive")) {
    await jmap([["Mailbox/set", { create: { a: { name: "Archive", role: "archive" } } }]]);
  }
  const [created] = await jmap([
    [
      "Email/set",
      {
        create: {
          m: {
            mailboxIds: { [inbox]: true },
            from: [{ name: "Alex Example", email: "alex@example.com" }],
            to: [{ email: USER }],
            subject: SUBJECT,
            textBody: [{ partId: "1", type: "text/plain" }],
            bodyValues: { 1: { value: "Shall we meet on Thursday?" } },
          },
        },
      },
    ],
  ]);
  assert.ok(created.created?.m, JSON.stringify(created));
}

/** Runs `body` inside the view titled `title`, then returns to the shell. */
async function inView(title, body) {
  await driver.findElement(By.css(`nav.rail button[aria-label="${title}"]`)).click();
  const frame = await driver.wait(until.elementLocated(By.css(`iframe[title="${title}"]`)), 10_000);
  await driver.switchTo().frame(frame);
  try {
    return await body();
  } finally {
    await driver.switchTo().defaultContent();
  }
}

const listed = () => driver.findElements(By.xpath(`//section[@aria-label="Messages"]//li[contains(., "${SUBJECT}")]`));

before(async () => {
  if (skip) return;
  await seed();
  app = await launch();
  driver = app.driver;
});

after(() => app?.close());

test("an account added through the dialog shows its Inbox", { skip }, async () => {
  await driver.findElement(By.css('nav.rail button[aria-label="Accounts"]')).click();
  const form = await driver.wait(until.elementLocated(By.css("dialog form")), 10_000);
  await form.findElement(By.css('input[autocomplete="email"]')).sendKeys(SERVER);
  await form.findElement(By.css("button.primary")).click();
  const username = await driver.wait(until.elementLocated(By.css('dialog input[autocomplete="username"]')), 20_000);
  await username.sendKeys(USER);
  await driver.findElement(By.css('dialog input[type="password"]')).sendKeys(PASSWORD);
  await driver.findElement(By.css("dialog form button.primary")).click();
  await driver.wait(until.elementLocated(By.css("dialog ul.accounts li")), 20_000);
  await driver.findElement(By.css('dialog button[aria-label="Close"]')).click();
});

test("the seeded message opens", { skip }, async () => {
  await inView("Mail", async () => {
    await driver.wait(async () => (await listed()).length === 1, 30_000);
    await (await listed())[0].findElement(By.css("button")).click();
    const heading = await driver.wait(until.elementLocated(By.css("article h1")), 10_000);
    assert.equal(await heading.getText(), SUBJECT);
  });
});

test("archiving takes it out of the Inbox, and Undo brings it back", { skip }, async () => {
  await inView("Mail", async () => {
    await driver.findElement(By.xpath('//article//button[normalize-space(.)="Archive"]')).click();
    await driver.wait(async () => (await listed()).length === 0, 10_000);
    await driver.findElement(By.xpath('//button[normalize-space(.)="Undo"]')).click();
    await driver.wait(async () => (await listed()).length === 1, 10_000);
  });
});

test("Create event hands the message to the calendar's form", { skip }, async () => {
  await inView("Mail", async () => {
    await (await listed())[0].findElement(By.css("button")).click();
    const action = await driver.wait(until.elementLocated(By.xpath('//article//button[normalize-space(.)="Create event"]')), 10_000);
    await action.click();
  });
  const frame = await driver.findElement(By.css('iframe[title="Calendar"]'));
  await driver.wait(until.elementIsVisible(frame), 10_000);
  await driver.switchTo().frame(frame);
  try {
    const title = await driver.wait(until.elementLocated(By.css("form input.title")), 10_000);
    await driver.wait(async () => (await title.getAttribute("value")) === SUBJECT, 10_000);
  } finally {
    await driver.switchTo().defaultContent();
  }
});
