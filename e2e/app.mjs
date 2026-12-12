// Starts the app under tauri-driver with a profile of its own and hands back a WebDriver
// session; scripts/e2e.sh sets up the display, D-Bus and keyring around it.
import { spawn } from "node:child_process";
import { mkdtempSync, rmSync } from "node:fs";
import { tmpdir } from "node:os";
import { join } from "node:path";

import { Builder, By, until } from "selenium-webdriver";

export { By, until };

const app = process.env.DOCKPOST_E2E_APP;
export const fixtures = process.env.DOCKPOST_E2E_FIXTURES ?? "";

/** A fresh app: empty data and settings, nothing installed, no accounts. */
export async function launch() {
  if (!app) throw new Error("run the end-to-end tests through scripts/e2e.sh");
  const profile = mkdtempSync(join(tmpdir(), "dockpost-e2e-"));
  const driver = spawn("tauri-driver", ["--port", "4444"], {
    env: {
      ...process.env,
      XDG_DATA_HOME: join(profile, "data"),
      XDG_CONFIG_HOME: join(profile, "config"),
      XDG_CACHE_HOME: join(profile, "cache"),
    },
    stdio: ["ignore", "inherit", "inherit"],
  });
  let session;
  const deadline = Date.now() + 30_000;
  while (!session) {
    // An app that fails to start leaves the request hanging, so each attempt is bounded.
    const attempt = new Builder()
      .usingServer("http://127.0.0.1:4444/")
      .withCapabilities({ browserName: "wry", "tauri:options": { application: app } })
      .build();
    const timeout = new Promise((_, reject) => setTimeout(() => reject(new Error("the app did not start")), 20_000));
    try {
      session = await Promise.race([attempt, timeout]);
    } catch (error) {
      if (Date.now() > deadline) {
        driver.kill();
        throw error;
      }
      await new Promise((resolve) => setTimeout(resolve, 300));
    }
  }
  await session.wait(until.elementLocated(By.css("nav.rail")), 20_000);
  return {
    driver: session,
    async close() {
      await session.quit().catch(() => {});
      driver.kill();
      // WebKit may still be writing its cache; a failed cleanup must not fail the after hook, which would leave its server open.
      try {
        rmSync(profile, { recursive: true, force: true, maxRetries: 10, retryDelay: 200 });
      } catch {}
    },
  };
}

/** The element whose text contains `text`, once it shows. */
export function byText(driver, text, timeout = 10_000) {
  const literal = text.includes("'") ? `"${text}"` : `'${text}'`;
  return driver.wait(until.elementLocated(By.xpath(`//*[contains(normalize-space(.), ${literal}) and not(*[contains(normalize-space(.), ${literal})])]`)), timeout);
}
