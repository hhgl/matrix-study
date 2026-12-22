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

describe("paper-mode layout guards", () => {
  const app = () => readFileSync(join(srcDir, "App.vue"), "utf8");

  it("wraps the pdf toolbar instead of squeezing buttons into vertical strips", () => {
    const css = app().slice(app().indexOf(".pdf-toolbar,"));
    const block = css.slice(0, css.indexOf("}", css.indexOf("flex-wrap")));
    expect(block).toContain("flex-wrap: wrap");
  });

  it("keeps toolbar buttons and page indicator on one text line", () => {
    const css = app();
    expect(css).toContain("white-space: nowrap");
  });

  it("never renders the center restore strip in docMode", () => {
    // In paper/spec mode the right pane is v-if'd away and the center pane is
    // flex-filled, so the layout composable still thinks "center collapsed"
    // (it subtracts the un-rendered right width). The floating "PDF" strip
    // must follow the right pane and disappear with it.
    const template = app().slice(0, app().indexOf("<style"));
    const at = template.indexOf('pane="center"');
    const divider = template.slice(
      template.lastIndexOf("<Divider", at),
      template.indexOf("/>", at),
    );
    expect(divider).toContain('v-if="!docMode"');
  });

  it("fills the center pane with flex-basis 0 in docMode", () => {
    const template = app().slice(0, app().indexOf("<style"));
    expect(template).toContain("{ flex: '1 1 0%', width: 'auto' }");
  });
});

describe("pdf viewer scroll stability", () => {
  const viewer = () => readFileSync(join(srcDir, "components/PdfViewer.vue"), "utf8");

  it("reserves the vertical scrollbar so the width-fit cannot oscillate", () => {
    // Regression: overflow:auto let a classic scrollbar appearing/disappearing
    // shift clientWidth by its own width; the width fit then resized the page
    // so its height crossed the viewport edge again, and the scrollbar kept
    // toggling (a shaking strip beside the page that never settles).
    const css = viewer();
    const at = css.indexOf(".canvas-wrap {");
    expect(at).toBeGreaterThan(0);
    const block = css.slice(at, css.indexOf("}", at));
    expect(block).toContain("overflow-y: scroll");
  });
});
