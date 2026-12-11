// Against the server scripts/stalwart-test-server.sh starts; skipped unless DOCKPOST_E2E_STALWART is set.
import assert from "node:assert/strict";
import { after, before, test } from "node:test";

import { By, launch, until } from "./app.mjs";

const SERVER = "http://localhost:8080";
const USER = "jane@example.com";
const PASSWORD = process.env.DOCKPOST_STALWART_PASSWORD ?? "dockpost-test";
const SUBJECT = `Planning meeting ${Date.now()}`;
const TASK = `Water the plants ${Date.now()}`;
const skip = !process.env.DOCKPOST_E2E_STALWART && "needs DOCKPOST_E2E_STALWART and the Stalwart test server";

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

/** The account's tasks as its CalDAV calendar keeps them: title, and whether done. */
async function serverTasks() {
  const response = await fetch(`${SERVER}/dav/cal/${encodeURIComponent(USER)}/default/`, {
    method: "REPORT",
    headers: {
      Authorization: `Basic ${Buffer.from(`${USER}:${PASSWORD}`).toString("base64")}`,
      Depth: "1",
      "Content-Type": "application/xml",
    },
    body: `<c:calendar-query xmlns:d="DAV:" xmlns:c="urn:ietf:params:xml:ns:caldav"><d:prop><c:calendar-data/></d:prop>
      <c:filter><c:comp-filter name="VCALENDAR"><c:comp-filter name="VTODO"/></c:comp-filter></c:filter></c:calendar-query>`,
  });
  const text = (await response.text()).replace(/\r?\n[ \t]/g, "");
  return [...text.matchAll(/BEGIN:VTODO([\s\S]*?)END:VTODO/g)].map(([, todo]) => ({
    title: /^SUMMARY:(.*)$/m.exec(todo)?.[1].trim(),
    done: /^STATUS:COMPLETED/m.test(todo),
  }));
}

/** Waits until the server keeps the task titled `title` in the state `done`. */
async function onServer(title, done) {
  await driver.wait(async () => (await serverTasks()).some((t) => t.title === title && t.done === done), 15_000, `${title} not on the server`);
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

/** Waits for `condition`; a timeout reports what the page shows instead. */
async function waitFor(condition, timeout = 10_000) {
  await driver.wait(condition, timeout).catch(async (error) => {
    const shown = await driver.executeScript("return document.body.textContent.replace(/\\s+/g, ' ')");
    throw new Error(`${error.name}: ${error.message}: ${shown}`);
  });
}

/** The roles of the folders the seeded message is in, as the server sees them. */
async function foldersOfSeeded() {
  const [{ list: boxes }, , { list: [email] }] = await jmap([
    ["Mailbox/get", { properties: ["role"] }],
    ["Email/query", { filter: { subject: SUBJECT } }],
    ["Email/get", { "#ids": { resultOf: "1", name: "Email/query", path: "/ids" }, properties: ["mailboxIds"] }],
  ]);
  return Object.keys(email.mailboxIds).map((id) => boxes.find((b) => b.id === id)?.role);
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
  await waitFor(until.elementLocated(By.css("dialog p.found")), 20_000);
  // Stalwart offers a browser sign-in too; the test signs in with the password.
  for (const radio of await driver.findElements(By.css('dialog input[type="radio"][value="password"]'))) await radio.click();
  const username = await driver.findElement(By.css('dialog input[autocomplete="username"]'));
  await username.sendKeys(USER);
  await driver.findElement(By.css('dialog input[type="password"]')).sendKeys(PASSWORD);
  await driver.findElement(By.css("dialog form button.primary")).click();
  await driver.wait(until.elementLocated(By.css("dialog ul.accounts li")), 20_000);
  await driver.findElement(By.css('dialog button[aria-label="Close"]')).click();
});

test("the seeded message opens", { skip }, async () => {
  await inView("Mail", async () => {
    const inbox = By.xpath('//nav//button[contains(@class, "folder")][.//span[@title="Inbox"]]');
    await driver.wait(until.elementLocated(inbox), 30_000);
    await driver.findElement(inbox).click();
    await waitFor(async () => (await listed()).length === 1, 30_000);
    await (await listed())[0].findElement(By.css("button")).click();
    const heading = await driver.wait(until.elementLocated(By.css("article h1")), 10_000);
    assert.equal(await heading.getText(), SUBJECT);
  });
});

test("archiving moves it to the Archive, and Undo brings it back", { skip }, async () => {
  await inView("Mail", async () => {
    await driver.findElement(By.xpath('//article//button[normalize-space(.)="Archive"]')).click();
    // The list catches up only later, so the toast and the server tell.
    const undo = await driver.wait(until.elementLocated(By.xpath('//button[normalize-space(.)="Undo"]')), 10_000, "no Undo");
    await driver.wait(async () => (await foldersOfSeeded()).join() === "archive", 10_000, "not archived on the server");
    await undo.click();
    await waitFor(async () => (await foldersOfSeeded()).join() === "inbox");
    // The reader re-renders as the message comes back: a missing or stale heading means "not yet".
    await waitFor(async () => (await driver.findElement(By.css("article h1")).then((h) => h.getText()).catch(() => "")) === SUBJECT);
  });
});

test("Create event hands the message to the calendar, and the saved event shows in the week", { skip }, async () => {
  await inView("Mail", async () => {
    const action = await driver.wait(until.elementLocated(By.xpath('//article//button[normalize-space(.)="Create event"]')), 10_000, "no Create event");
    await action.click();
  });
  const frame = await driver.findElement(By.css('iframe[title="Calendar"]'));
  await driver.wait(until.elementIsVisible(frame), 10_000, "calendar not shown");
  await driver.switchTo().frame(frame);
  try {
    const title = await driver.wait(until.elementLocated(By.css("form input.title")), 10_000, "no event form");
    await driver.wait(async () => (await title.getProperty("value")) === SUBJECT, 10_000, "title not prefilled");
    await driver.findElement(By.css('form button[type="submit"]')).click();
    await waitFor(until.elementLocated(By.xpath(`//*[contains(@class, "event")]//strong[normalize-space(.)="${SUBJECT}"]`)));
  } finally {
    await driver.switchTo().defaultContent();
  }
});

test("the account's tasks come over CalDAV: added, edited and completed on the server", { skip }, async () => {
  await inView("Tasks", async () => {
    const list = By.xpath(`//aside//button[.//span[contains(., "${USER}")]]`);
    await waitFor(until.elementLocated(list), 30_000);
    await driver.findElement(list).click();
    await driver.findElement(By.css("form.add input")).sendKeys(TASK, "\uE007");
    await onServer(TASK, false);

    const row = By.xpath(`//li[.//button[contains(@class, "title")][contains(., "${TASK}")]]`);
    await waitFor(until.elementLocated(row));
    await driver.findElement(row).findElement(By.css("button.title")).click();
    const title = await driver.wait(until.elementLocated(By.css("form.edit input.big")), 10_000);
    await title.sendKeys(" now");
    await driver.findElement(By.xpath('//form[contains(@class, "edit")]//button[normalize-space(.)="Save"]')).click();
    await onServer(`${TASK} now`, false);

    const edited = By.xpath(`//li[.//button[contains(@class, "title")][contains(., "${TASK} now")]]`);
    await waitFor(until.elementLocated(edited));
    await driver.findElement(edited).findElement(By.css('input[type="checkbox"]')).click();
    await onServer(`${TASK} now`, true);
  });
});
