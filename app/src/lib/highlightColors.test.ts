import { describe, it, expect } from "vitest";
import { readFileSync } from "node:fs";
import { join } from "node:path";
import { DEFAULT_HIGHLIGHT_COLOR, HIGHLIGHT_COLORS, HIGHLIGHT_SWATCH, isHighlightColor } from "./highlightColors";

describe("highlight colours", () => {
  it("goes warm to cool with the default among them", () => {
    expect([...HIGHLIGHT_COLORS]).toEqual(["red", "orange", "yellow", "green", "blue", "purple", "pink"]);
    expect(HIGHLIGHT_COLORS).toContain(DEFAULT_HIGHLIGHT_COLOR);
  });

  it("every colour has a swatch for the popover dots", () => {
    for (const color of HIGHLIGHT_COLORS) expect(HIGHLIGHT_SWATCH[color]).toMatch(/^#[0-9a-f]{6}$/i);
  });

  it("is the list the backend accepts (it silently turns unknown colours into yellow)", () => {
    const rust = readFileSync(join(process.cwd(), "src-tauri/src/highlight.rs"), "utf8");
    const table = rust.match(/pub const COLORS: \[&str; \d+\] = \[([^\]]+)\]/)?.[1] ?? "";
    const backend = [...table.matchAll(/"([a-z]+)"/g)].map((m) => m[1]);
    expect([...HIGHLIGHT_COLORS]).toEqual(backend);
  });

  it("recognises only known colours", () => {
    expect(isHighlightColor("purple")).toBe(true);
    expect(isHighlightColor("nope")).toBe(false);
  });
});
