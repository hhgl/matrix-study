// Design-token guard: every `var(--x)` a component uses must be defined in the
// :root block of App.vue. Missing tokens fail silently in the browser (the rule
// becomes invalid), which is exactly how the add-course dialog once rendered
// fully transparent. This test keeps that class of bug from coming back.
import { describe, expect, it } from "vitest";
import { readFileSync, readdirSync, statSync } from "node:fs";
import { join } from "node:path";

const srcDir = join(process.cwd(), "src");

function vueFiles(dir: string): string[] {
  const out: string[] = [];
  for (const entry of readdirSync(dir)) {
    const path = join(dir, entry);
    if (statSync(path).isDirectory()) {
      out.push(...vueFiles(path));
    } else if (entry.endsWith(".vue")) {
      out.push(path);
    }
  }
  return out;
}

function usedTokens(source: string): string[] {
  const tokens = new Set<string>();
  for (const match of source.matchAll(/var\((--[a-z0-9-]+)/g)) {
    tokens.add(match[1]);
  }
  return [...tokens];
}

describe("design tokens", () => {
  it("defines every CSS custom property used by components", () => {
    const app = readFileSync(join(srcDir, "App.vue"), "utf8");
    const rootBlock = app.slice(app.indexOf(":root {"), app.indexOf("}", app.indexOf(":root {")));
    const defined = new Set(
      [...rootBlock.matchAll(/(--[a-z0-9-]+)\s*:/g)].map((match) => match[1]),
    );
    expect(defined.size).toBeGreaterThan(5);

    const missing: string[] = [];
    for (const file of [...vueFiles(srcDir), join(srcDir, "App.vue")]) {
      for (const token of usedTokens(readFileSync(file, "utf8"))) {
        if (!defined.has(token)) {
          missing.push(`${token} (${file.replace(srcDir, "")})`);
        }
      }
    }
    expect([...new Set(missing)].sort()).toEqual([]);
  });
});
