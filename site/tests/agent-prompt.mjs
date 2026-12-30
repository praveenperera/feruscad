// The parts of a design tool that a coding agent uses: the starter model and the prompt that names it
import assert from "node:assert/strict";
import { readFileSync, writeFileSync } from "node:fs";
import { join, resolve } from "node:path";

const SKILL = "https://raw.githubusercontent.com/praveenperera/feruscad/master/skills/feruscad/SKILL.md";

/** Call it on a page that nobody has edited yet. `UPDATE_STARTERS=1` writes the starter in place of comparing it */
export async function assertStarter(page, tool) {
  const file = join(resolve("site"), "tools", tool, "starter.fcad");
  const source = await page.locator("#code").textContent();
  assert.match(source, /^fn build\(\) -> Result<Design>/m, `${tool}: the page starts with a model`);
  if (process.env.UPDATE_STARTERS) writeFileSync(file, source);
  assert.equal(readFileSync(file, "utf8"), source,
    `${tool}/starter.fcad is not the default model of the page. Run UPDATE_STARTERS=1 node site/tests/${tool}.mjs`);
}

export async function assertAgentPrompt(page, tool, label) {
  const prompt = page.locator("#prompt");
  assert.equal(await prompt.isVisible(), false, `${label}: the prompt starts closed`);
  await page.click("#agent summary");
  assert.equal(await prompt.isVisible(), true, `${label}: the prompt opens`);
  assert.match(await page.locator("#agent summary").innerText(), /^Use with an AI agent/);

  const text = await prompt.textContent();
  for (const words of [SKILL, `https://feruscad.com/tools/${tool}/starter.fcad`, "My request (replace this with your own):", "ask me before you install",
    "save it as ", "feruscad check ", "feruscad test ", "feruscad look ", "feruscad export ", "edited .fcad file", "printable .3mf file"]) {
    assert.ok(text.includes(words), `${label}: the prompt has "${words}"`);
  }
  const room = await prompt.evaluate((own) => ({ inner: own.scrollWidth - own.clientWidth, right: own.getBoundingClientRect().right - document.documentElement.clientWidth }));
  assert.ok(room.inner <= 0 && room.right <= 0, `${label}: the prompt wraps`);

  await page.evaluate(() => {
    window.copied = [];
    Object.defineProperty(navigator, "clipboard", { configurable: true, value: { writeText: async (own) => { window.copied.push(own); } } });
  });
  await page.click("#copy-prompt");
  assert.equal(await page.locator("#copy-prompt").textContent(), "Copied");
  assert.deepEqual(await page.evaluate(() => window.copied), [text], `${label}: the copied text is the whole prompt`);
  await page.waitForFunction(() => document.getElementById("copy-prompt").textContent === "Copy prompt");

  await page.evaluate(() => Object.defineProperty(navigator, "clipboard", { configurable: true, value: undefined }));
  await page.click("#copy-prompt");
  assert.equal(await page.locator("#copy-prompt").textContent(), "Selected");
  assert.equal(await page.evaluate(() => getSelection().toString().trim()), text.trim(), `${label}: without a clipboard the prompt is selected`);
  await page.click("#agent summary");
  assert.equal(await prompt.isVisible(), false, `${label}: the prompt closes`);
}
